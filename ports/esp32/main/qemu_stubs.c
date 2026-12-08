/*
 * QEMU test build only (idf.py -DFERRITE_QEMU=1, see qemu/run.sh): Espressif's QEMU has
 * no USB-Serial/JTAG and no RM67162, so the display and the host link are replaced by
 * stubs, and a fixed script plays the part of keybridge (files and commands at given
 * frames). The display stub keeps the real interface (two strip buffers, windows) and
 * counts pixels, so the Rust display path runs unchanged.
 */
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "esp_err.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "amoled.h"
#include "hostlink.h"

/* ---- display */
static uint16_t s_buf[2][AMOLED_STRIP_PIXELS] __attribute__((aligned(4)));
static int s_next;
static uint64_t s_pixels, s_windows;

esp_err_t amoled_init(void) { return ESP_OK; }
void amoled_set_brightness(uint8_t level) {}
void amoled_fill_rect(int x, int y, int w, int h, uint16_t c) {}
void amoled_begin(int x, int y, int w, int h) { s_windows++; }
uint16_t *amoled_buffer(void) { return s_buf[s_next]; }
void amoled_send(uint16_t *buf, size_t pixels)
{
    s_pixels += pixels;
    s_next = (buf == s_buf[0]) ? 1 : 0;
}
void amoled_end(void) {}

/* ---- host link: a script */
extern const uint8_t hello_tap_start[] asm("_binary_hello_tap_start");
extern const uint8_t hello_tap_end[] asm("_binary_hello_tap_end");
extern const uint8_t horace_tzx_start[] asm("_binary_horace_tzx_start");
extern const uint8_t horace_tzx_end[] asm("_binary_horace_tzx_end");
extern const uint8_t test128_z80_start[] asm("_binary_test128_z80_start");
extern const uint8_t test128_z80_end[] asm("_binary_test128_z80_end");

typedef struct { int frame; char kind; const char *text; const uint8_t *start, *end; } step_t;

#ifndef QEMU_PROFILE
/* Measurements are taken between two "stats" (each prints and clears the counters). */
static const step_t SCRIPT[] = {
    { 100, 'C', "selftest full", NULL, NULL },
    { 250, 'C', "stats", NULL, NULL },
    { 750, 'C', "stats", NULL, NULL },                       /* 48K BASIC, idle */
    { 760, 'F', "hello.tap", hello_tap_start, hello_tap_end },
    { 1100, 'C', "stats", NULL, NULL },
    { 1600, 'C', "stats", NULL, NULL },                      /* hello.tap running */
    { 1610, 'C', "pixel", NULL, NULL },
    { 1700, 'C', "stats", NULL, NULL },
    { 2200, 'C', "stats", NULL, NULL },                      /* hello.tap, pixel view */
    { 2210, 'C', "fill", NULL, NULL },
    { 2220, 'F', "horace.tzx", horace_tzx_start, horace_tzx_end },
    { 3300, 'C', "stats", NULL, NULL },                      /* tape loading (turbo/real signal parts) */
    { 3800, 'C', "stats", NULL, NULL },                      /* game */
    { 3810, 'C', "128k", NULL, NULL },
    { 4100, 'C', "stats", NULL, NULL },
    { 4600, 'C', "stats", NULL, NULL },                      /* 128K menu, idle */
    { 4610, 'F', "test128.z80", test128_z80_start, test128_z80_end },
    { 4700, 'C', "stats", NULL, NULL },
    { 5200, 'C', "stats", NULL, NULL },                      /* 128K BASIC program with PLAY (AY) */
    { 5210, 'C', "48k", NULL, NULL },
    { 5300, 'C', "qemu-done", NULL, NULL },
};
#else
/* Profiling run (qemu/profile.sh): every command delivery calls qemu_mark(), which the
   trace profiler uses to cut the profile; intervals of 50 frames. */
static const step_t SCRIPT[] = {
    { 150, 'C', "stats", NULL, NULL },
    { 200, 'C', "stats", NULL, NULL },                       /* 1: 48K BASIC, idle */
    { 210, 'F', "hello.tap", hello_tap_start, hello_tap_end },
    { 600, 'C', "stats", NULL, NULL },
    { 650, 'C', "stats", NULL, NULL },                       /* 3: hello.tap running */
    { 660, 'F', "horace.tzx", horace_tzx_start, horace_tzx_end },
    { 1500, 'C', "stats", NULL, NULL },
    { 1550, 'C', "stats", NULL, NULL },                      /* 5: horace */
    { 1560, 'C', "128k", NULL, NULL },
    { 1700, 'C', "stats", NULL, NULL },
    { 1750, 'C', "stats", NULL, NULL },                      /* 8: 128K menu */
    { 1760, 'F', "test128.z80", test128_z80_start, test128_z80_end },
    { 1850, 'C', "stats", NULL, NULL },
    { 1900, 'C', "stats", NULL, NULL },                      /* 10: 128K PLAY */
    { 1910, 'C', "qemu-done", NULL, NULL },
};
#endif

/* Called at every scripted command (a recognisable PC for qemu/tbprof). */
void __attribute__((noinline)) qemu_mark(int n)
{
    __asm__ volatile("" ::: "memory");
}

static int s_frame, s_pos;

void hostlink_start(void) { ESP_LOGI("hostlink", "QEMU stub: scripted input"); }
bool hostlink_get_key(hostlink_key_t *ev) { return false; }

bool hostlink_get_file(hostlink_file_t *f)
{
    if (s_pos >= (int)(sizeof SCRIPT / sizeof SCRIPT[0])) return false;
    const step_t *s = &SCRIPT[s_pos];
    if (s->kind != 'F' || s_frame < s->frame) return false;
    s_pos++;
    memset(f, 0, sizeof *f);
    strncpy(f->name, s->text, sizeof f->name - 1);
    f->len = s->end - s->start;
    f->data = heap_caps_malloc(f->len, MALLOC_CAP_SPIRAM);
    memcpy(f->data, s->start, f->len);
    return true;
}

bool hostlink_get_cmd(char *buf, size_t len)
{
    s_frame++;   /* called once per emulated frame */
    if (s_pos >= (int)(sizeof SCRIPT / sizeof SCRIPT[0])) return false;
    const step_t *s = &SCRIPT[s_pos];
    if (s->kind != 'C' || s_frame < s->frame) return false;
    s_pos++;
    qemu_mark(s_pos);
    if (!strcmp(s->text, "qemu-done")) {
        printf("QEMU-DONE frames=%d pixels=%llu windows=%llu\n", s_frame,
               (unsigned long long)s_pixels, (unsigned long long)s_windows);
        fflush(stdout);
        return false;
    }
    strncpy(buf, s->text, len - 1);
    buf[len - 1] = 0;
    printf("[script] frame %d: %s (display: %llu pixels, %llu windows so far)\n", s_frame, buf,
           (unsigned long long)s_pixels, (unsigned long long)s_windows);
    return true;
}
