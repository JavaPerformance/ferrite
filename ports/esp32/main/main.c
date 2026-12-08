/*
 * Ferrite ZX Spectrum on the LilyGO T-Display-S3 AMOLED: C glue.
 *
 * The emulator and the picture conversion are Rust (../rust, linked as a staticlib).
 * This file starts the shared C components (display, USB host link, app switch),
 * configures the buttons and runs the two Rust loops as FreeRTOS tasks:
 *   core 1: ferrite_emu_main()     - input, emulation, frame pacing
 *   core 0: ferrite_display_main() - framebuffer -> RGB565 -> QSPI DMA
 * plus a few FreeRTOS helpers the Rust side calls (FreeRTOS's API is mostly macros).
 */
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "freertos/semphr.h"
#include "driver/gpio.h"
#include "esp_timer.h"
#include "esp_log.h"
#include "esp_heap_caps.h"
#include "esp_cpu.h"
#include "esp_memory_utils.h"
#include "amoled.h"
#include "hostlink.h"
#include "appswitch.h"

#define PIN_BTN_BOOT 0
#define PIN_BTN_2    21

void ferrite_emu_main(void);
void ferrite_display_main(void);

static SemaphoreHandle_t s_frame_ready;  /* emu -> display: a frame was posted */
static SemaphoreHandle_t s_display_idle; /* display -> emu: done with the posted frame */
static SemaphoreHandle_t s_tick;         /* frame timer -> emu */
static esp_timer_handle_t s_timer;
static int64_t s_period_us;

/* ---- helpers for the Rust side */

void fe_frame_post(void) { xSemaphoreGive(s_frame_ready); }
void fe_frame_wait(void) { xSemaphoreTake(s_frame_ready, portMAX_DELAY); }
void fe_idle_post(void) { xSemaphoreGive(s_display_idle); }
bool fe_idle_wait(uint32_t ms)
{
    return xSemaphoreTake(s_display_idle, ms == UINT32_MAX ? portMAX_DELAY : pdMS_TO_TICKS(ms)) == pdTRUE;
}
void fe_tick_wait(void) { xSemaphoreTake(s_tick, portMAX_DELAY); }
void fe_delay_ms(uint32_t ms) { vTaskDelay(pdMS_TO_TICKS(ms)); }
uint32_t fe_stack_free(void) { return uxTaskGetStackHighWaterMark(NULL); }
uint32_t fe_cycles(void) { return esp_cpu_get_cycle_count(); }
bool fe_is_psram(const void *p) { return esp_ptr_external_ram(p); }

static void tick_cb(void *arg) { xSemaphoreGive(s_tick); }

/* Frame timer period (the 48K runs at 50.08 Hz, the 128K at 50.02 Hz). */
void fe_set_frame_period(uint32_t us)
{
    if (s_period_us == us) return;
    s_period_us = us;
    esp_timer_stop(s_timer);
    ESP_ERROR_CHECK(esp_timer_start_periodic(s_timer, us));
}

#ifdef FERRITE_QEMU
bool fe_button_down(int which) { return false; }
/* QEMU -icount: run emulation and display one after the other, so that each one's
   time is its own instruction count (the two cores share one virtual clock). */
bool fe_serialize(void) { return true; }
#else
bool fe_button_down(int which) { return gpio_get_level(which ? PIN_BTN_2 : PIN_BTN_BOOT) == 0; }
bool fe_serialize(void) { return false; }
#endif

static void emu_task(void *arg) { ferrite_emu_main(); }
static void display_task(void *arg) { ferrite_display_main(); }

void app_main(void)
{
    hostlink_start();
    appswitch_init();
    ESP_ERROR_CHECK(amoled_init());
    gpio_config_t in = {
        .pin_bit_mask = (1ULL << PIN_BTN_BOOT) | (1ULL << PIN_BTN_2),
        .mode = GPIO_MODE_INPUT,
        .pull_up_en = GPIO_PULLUP_ENABLE,
    };
    ESP_ERROR_CHECK(gpio_config(&in));

    s_frame_ready = xSemaphoreCreateBinary();
    s_display_idle = xSemaphoreCreateBinary();
    s_tick = xSemaphoreCreateBinary();
    xSemaphoreGive(s_display_idle);
    const esp_timer_create_args_t targs = { .callback = tick_cb, .name = "frame" };
    ESP_ERROR_CHECK(esp_timer_create(&targs, &s_timer));
    fe_set_frame_period(20000);

    xTaskCreatePinnedToCore(display_task, "display", 8192, NULL, 4, NULL, 0);
    /* zx::Machine (6.3 KB) is built on the stack before it is boxed, more than once
       in the self-test: 48 KB leaves room. */
    xTaskCreatePinnedToCore(emu_task, "emu", 49152, NULL, 5, NULL, 1);
}
