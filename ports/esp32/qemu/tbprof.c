/*
 * tbprof: instruction profile from QEMU's "-d in_asm,exec,nochain" log on stdin.
 * Counts executed guest instructions per translation block start PC and per CPU;
 * every time CPU <cpu> enters MARK_PC (qemu_mark() in main/qemu_stubs.c) the profile
 * so far is written to PREFIX.<n>.tsv (pc, instructions, executions) and reset.
 *
 *   qemu ... -d in_asm,exec,nochain -D /dev/stdout | tbprof MARK_PC CPU PREFIX
 */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define HBITS 20
#define HSIZE (1u << HBITS)
typedef struct { uint32_t pc; uint32_t ninsn; uint64_t insns, execs; } ent;
static ent tab[HSIZE];

static ent *get(uint32_t pc)
{
    uint32_t h = (pc * 2654435761u) >> (32 - HBITS);
    while (tab[h].pc && tab[h].pc != pc) h = (h + 1) & (HSIZE - 1);
    tab[h].pc = pc;
    return &tab[h];
}

int main(int argc, char **argv)
{
    if (argc < 4) { fprintf(stderr, "usage: tbprof MARK_PC CPU PREFIX\n"); return 2; }
    uint32_t mark = (uint32_t)strtoul(argv[1], NULL, 16);
    int want_cpu = atoi(argv[2]);
    const char *prefix = argv[3];
    static char line[4096];
    int in_block = 0, nmark = 0;
    uint32_t block_pc = 0, block_n = 0;
    uint64_t total = 0;
    while (fgets(line, sizeof line, stdin)) {
        if (in_block) {
            if (line[0] == '0' && line[1] == 'x') {
                uint32_t pc = (uint32_t)strtoul(line, NULL, 16);
                if (block_n == 0) block_pc = pc;
                block_n++;
                continue;
            }
            if (block_n) get(block_pc)->ninsn = block_n;
            in_block = 0;
        }
        if (!strncmp(line, "IN:", 3)) { in_block = 1; block_n = 0; continue; }
        if (strncmp(line, "Trace ", 6)) continue;
        int cpu = atoi(line + 6);
        char *br = strchr(line, '[');
        if (!br) continue;
        char *s1 = strchr(br, '/');
        if (!s1) continue;
        uint32_t pc = (uint32_t)strtoull(s1 + 1, NULL, 16);
        if (cpu != want_cpu) continue;
        if (pc == mark) {
            char name[512];
            snprintf(name, sizeof name, "%s.%d.tsv", prefix, nmark++);
            FILE *f = fopen(name, "w");
            for (uint32_t i = 0; i < HSIZE; i++)
                if (tab[i].pc && tab[i].execs) {
                    fprintf(f, "%08x\t%llu\t%llu\n", tab[i].pc, (unsigned long long)tab[i].insns,
                            (unsigned long long)tab[i].execs);
                    tab[i].insns = tab[i].execs = 0;
                }
            fclose(f);
            fprintf(stderr, "tbprof: mark %d: %llu instructions\n", nmark - 1, (unsigned long long)total);
            fflush(stderr);
            total = 0;
            continue;
        }
        ent *e = get(pc);
        uint32_t n = e->ninsn ? e->ninsn : 1;
        e->insns += n;
        e->execs++;
        total += n;
    }
    return 0;
}
