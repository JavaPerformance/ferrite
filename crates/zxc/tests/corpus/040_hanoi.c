// expect: 2023
// host: yes
int moves;
int pegs[3];

void hanoi(int n, int from, int to, int via)
{
    if (n == 0) return;
    hanoi(n - 1, from, via, to);
    pegs[from]--;
    pegs[to]++;
    moves++;
    hanoi(n - 1, via, to, from);
}

int main(void)
{
    pegs[0] = 10;
    hanoi(10, 0, 2, 1);
    return moves + pegs[2] * 100;
}
