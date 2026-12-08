// expect: 8219
// host: yes
struct inner { int vals[3]; struct inner *self; };
struct outer { char tag; struct inner in; struct inner *pin; };

int main(void)
{
    struct inner i2 = { { 7, 8, 9 }, 0 };
    struct outer o;
    struct outer *po = &o;
    o.tag = 1;
    o.in.vals[0] = 1; o.in.vals[1] = 2; o.in.vals[2] = 3;
    o.in.self = &o.in;
    o.pin = &i2;
    i2.self = &i2;
    po->in.self->vals[1] += 10;
    po->pin->self->vals[2] *= 2;
    return o.in.vals[1] * 100 + i2.vals[2] + (&po->in)->vals[0] + po->pin->vals[0] * 1000;
}
