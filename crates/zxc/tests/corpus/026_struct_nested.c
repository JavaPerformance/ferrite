// expect: 464
// host: yes
struct item { char name[8]; int qty; int price; };
struct inv { int n; struct item items[4]; };

struct inv shop = { 3, { { "apple", 5, 30 }, { "pear", 2, 45 }, { "plum", 10, 12 } } };

int total(const struct inv *v)
{
    int i, t = 0;
    for (i = 0; i < v->n; i++)
        t += v->items[i].qty * v->items[i].price;
    return t;
}

int main(void)
{
    shop.items[3].qty = 1;
    shop.items[3].price = 7;
    shop.n++;
    return total(&shop) + shop.items[1].name[2];
}
