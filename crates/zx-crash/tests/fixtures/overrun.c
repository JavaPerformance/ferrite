/* A constructed crash for the crash walk-back (docs/studio/S8.md):
   spawn_wave fills a local array of eight enemies, and a big wave
   spawns a smaller one behind it (so the function is recursive and its
   locals live on the stack). From frame 120 on comes the boss wave of
   twelve, and the loop writes past the end of the array: over the
   saved frame pointer, then over the return address. */

#define MAX_ENEMIES 8

unsigned int frames;
unsigned int score;
unsigned char wave_size;

void spawn_wave(unsigned char count)
{
    unsigned int enemies[MAX_ENEMIES];
    unsigned char i;
    wave_size = count;
    for (i = 0; i < wave_size; i++) {
        enemies[i] = 0;
    }
    if (count > 4 && count <= MAX_ENEMIES) {
        spawn_wave(count - 4);
    }
    score += enemies[0] + count;
}

void update(void)
{
    frames++;
    if (frames < 120) {
        spawn_wave(4);
    } else {
        spawn_wave(MAX_ENEMIES + 4);
    }
}

int main(void)
{
    for (;;) {
        __builtin_halt();
        update();
    }
    return 0;
}
