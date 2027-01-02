/*
 * Guest side of the Bluetooth link. Installed in the emulator as
 * /usr/bin/bluetooth, because the receiver only accepts that program. The
 * computer pairs with the phone and hands over its Android Auto channel:
 * first the 18-byte "APS1" introduction, then the unmodified stream.
 * Usage: bluetooth <ip> <tcp port>
 */
#include <arpa/inet.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
static int all(int fd, const char *b, int n)
{
    while (n) { int r = send(fd, b, n, MSG_NOSIGNAL); if (r <= 0) return -1; b += r; n -= r; }
    return 0;
}
int main(int c, char **v)
{
    char b[4096];
    setvbuf(stdout, 0, _IONBF, 0);
    for (; c == 3; sleep(1)) {
        struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(atoi(v[2]))};
        struct sockaddr_un u = {.sun_family = AF_UNIX, .sun_path = "/var/run/avh-rcv/spp"};
        inet_pton(AF_INET, v[1], &a.sin_addr);
        int s = socket(AF_INET, SOCK_STREAM, 0), r = socket(AF_UNIX, SOCK_STREAM, 0);
        if (!connect(s, (void *)&a, sizeof a) && recv(s, b, 18, MSG_WAITALL) == 18) {
            unsigned long up = 0, down = 0;
            if (connect(r, (void *)&u, sizeof u) || all(r, b, 18)) puts("BLUETOOTH phone arrived, receiver not ready");
            else {
                printf("BLUETOOTH phone connected, service %d\n", b[4]);
                for (;;) {
                    struct pollfd p[2] = {{s, POLLIN, 0}, {r, POLLIN, 0}}; int n, i;
                    if (poll(p, 2, -1) < 0) break;
                    i = p[0].revents ? 0 : 1;
                    n = read(p[i].fd, b, sizeof b);
                    if (n <= 0 || all(p[!i].fd, b, n)) break;
                    *(i ? &down : &up) += n;
                }
                printf("BLUETOOTH closed, %lu bytes from phone, %lu to phone\n", up, down);
            }
        }
        close(s); close(r);
    }
    return 2;
}
