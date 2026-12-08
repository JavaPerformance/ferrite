// expect: 3025
// host: yes
struct node { int v; struct node *next; };
struct node pool[32];
int used;

struct node *push(struct node *head, int v)
{
    struct node *n = &pool[used++];
    n->v = v;
    n->next = head;
    return n;
}

struct node *reverse(struct node *h)
{
    struct node *prev = 0;
    while (h) { struct node *n = h->next; h->next = prev; prev = h; h = n; }
    return prev;
}

int main(void)
{
    struct node *l = 0, *p;
    int i, r = 0, k = 1;
    for (i = 1; i <= 10; i++) l = push(l, i * i);
    l = reverse(l);
    for (p = l; p; p = p->next) r += p->v * k++;
    return r;
}
