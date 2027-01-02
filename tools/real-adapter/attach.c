/* Guest side: hand each bridge connection to vhci-hcd, and reconnect whenever
 * the adapter re-enumerates. Usage: attach <ip> <tcp port> <vhci port> */
#include <arpa/inet.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>
static const char *ctl = "/sys/devices/platform/vhci_hcd/"; /* Linux 6 adds ".0" */
static int ctl_open(const char *name, int flags)
{
    char p[96]; snprintf(p, sizeof p, "%s%s", ctl, name);
    return open(p, flags);
}
static int busy(int port)
{
    char b[2048], *l = b; int f = ctl_open("status", O_RDONLY), n = read(f, b, sizeof b - 1), p, st;
    close(f); if (n <= 0) return 0; b[n] = 0;
    while ((l = strchr(l, '\n'))) {
        l++; if (!strncmp(l, "hs", 2) || !strncmp(l, "ss", 2)) l += 2; /* Linux 6 names the hub first */
        if (sscanf(l, "%d %d", &p, &st) == 2 && p == port) return st != 4;
    }
    return 0;
}
/* The hub thread removes the old device on its own schedule. Attaching before
 * it has done so leaves the port enabled, and its reset then drops the new
 * device to full speed, which makes the AIC driver restart the adapter. */
static int present(int port)
{
    char p[96];
    for (int bus = 1; bus < 9; bus++) {
        snprintf(p, sizeof p, "%susb%d/%d-%d", ctl, bus, bus, port + 1);
        if (!access(p, F_OK)) return 1;
    }
    return 0;
}
int main(int c, char **v)
{
    if (c != 4) return 2;
    int port = atoi(v[3]), one = 1; setvbuf(stdout, 0, _IONBF, 0);
    if (access(ctl, F_OK)) ctl = "/sys/devices/platform/vhci_hcd.0/";
    for (;; usleep(200000)) {
        struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(atoi(v[2]))}; uint32_t h[2]; char l[64];
        inet_pton(AF_INET, v[1], &a.sin_addr);
        int s = socket(AF_INET, SOCK_STREAM, 0);
        setsockopt(s, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one);
        if (connect(s, (void *)&a, sizeof a) || recv(s, h, 8, MSG_WAITALL) != 8 || ntohl(h[0]) != 0x41564831) { close(s); sleep(1); continue; }
        int n = snprintf(l, sizeof l, "%d %d 65537 %d\n", port, s, (int)ntohl(h[1])), f = ctl_open("attach", O_WRONLY);
        int ok = write(f, l, n) == n; close(f); close(s);
        printf("ATTACH %s\n", ok ? "ok" : "failed");
        usleep(300000); while (ok && busy(port)) usleep(100000);
        puts("ATTACH released");
        for (int i = 0; present(port); i++) { if (i == 50) puts("ATTACH waiting for the old device to go"); usleep(100000); }
        sleep(1); /* let the hub finish the disconnect, as a real cable would */
    }
}
