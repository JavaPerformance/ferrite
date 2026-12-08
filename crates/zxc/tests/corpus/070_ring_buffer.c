// expect: 15825
// host: yes
#define SIZE 8
struct ring { unsigned char data[SIZE]; unsigned char head, tail, count; };

int put(struct ring *r, unsigned char v)
{
    if (r->count == SIZE) return 0;
    r->data[r->head] = v;
    r->head = (r->head + 1) % SIZE;
    r->count++;
    return 1;
}

int get(struct ring *r)
{
    int v;
    if (!r->count) return -1;
    v = r->data[r->tail];
    r->tail = (r->tail + 1) & (SIZE - 1);
    r->count--;
    return v;
}

int main(void)
{
    struct ring r = { { 0 }, 0, 0, 0 };
    int i, s = 0, dropped = 0;
    for (i = 0; i < 20; i++) {
        if (!put(&r, (unsigned char)(i * 13))) dropped++;
        if (i % 3 == 0) s += get(&r);
    }
    while (r.count) s += get(&r);
    return s * 10 + dropped + (get(&r) == -1) * 1000;
}
