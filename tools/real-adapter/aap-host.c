/*
 * Stands in for the part of Pioneer's system that starts the Android Auto
 * program and answers it. Pioneer's own aap_manager holds the session with
 * the phone. This only sends it the unit's settings, grants sound and screen,
 * and passes touches from the window.
 * Usage: aap-host <ip> <tcp port> [laptop Bluetooth address]
 */
#include <arpa/inet.h>
#include <fcntl.h>
#include <glob.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#ifndef PROGRAM
#define PROGRAM "/usr/bin/aap_manager"
#define PATH "/tmp/aap_manager_socket"
#endif
enum { STATE = 10, TOUCH = 20, SCREEN = 21 };
enum { AWAY, CONNECTED, SHOWN };
static int manager = -1, screen = -1, state; static pid_t child; static const char *bluetooth = "";
static void tell(int type, int id, const void *data, unsigned n)
{
    unsigned char b[256] = {type, id, n, n >> 8}; if (data) memcpy(b + 4, data, n);
    if (manager >= 0 && send(manager, b, n + 4, MSG_NOSIGNAL) < 0) perror("AAPHOST send");
}
#define words(id, ...) do { uint32_t w_[] = {__VA_ARGS__}; tell(0, id, w_, sizeof w_); } while (0)
#define bytes(id, ...) do { uint8_t w_[] = {__VA_ARGS__}; tell(0, id, w_, sizeof w_); } while (0)
static void text(int id, const char *s) { char b[64] = {0}; snprintf(b, sizeof b, "%s", s); tell(0, id, b, sizeof b); }
static void report(int now)
{
    unsigned char m[12] = {STATE, 0, 0, 0, 4}; m[8] = state = now;
    if (screen >= 0 && send(screen, m, 12, MSG_NOSIGNAL) != 12) { close(screen); screen = -1; }
}
static void settings(void)
{
    struct { uint8_t codec, bits, channels, pad; uint32_t rate; } sound[4] = {{1, 16, 1, 0, 16000}, {1, 16, 1, 0, 16000}, {1, 16, 2, 0, 48000}};
    uint8_t keys[29] = {0}, bt[20] = {0};
    bytes(75, 3, 1);                                  /* H.264 */
    words(36, 0);
    tell(0, 60, 0, 0);
    tell(0, 2, sound, sizeof sound);                  /* guidance, system, media */
    text(61, "Pioneer"); text(62, "Emulator"); text(63, "2018"); text(64, "0001");
    text(65, "Pioneer"); text(66, "AVH-Z5190BT"); text(67, "8.11"); text(68, "8.11");
    bytes(12, 1, 2, 1);                               /* USB, driver on the right */
    words(30, 800, 480, 1);
    keys[0] = 1 << 2 | 1 << 3; tell(0, 31, keys, sizeof keys); /* Home, Back */
    words(37, 1 << 12 | 1 << 9 | 1 << 6);             /* driving status, night, brake: see log */
    { struct { uint8_t size, fps, pad[2]; uint32_t v[5]; } v = {0, 0, {0}, {160, 0, 0, 0, 10000}}; tell(0, 76, &v, sizeof v); } /* dpi, margins, extra decoder frames, 1:1 pixels */
    if (*bluetooth) { snprintf((char *)bt, 18, "%s", bluetooth); bt[18] = 2; tell(0, 8, bt, sizeof bt); }
    { struct { uint32_t rate; uint8_t bits, channels, pad[2]; } mic = {16000, 16, 1, {0}}; tell(0, 5, &mic, sizeof mic); }
    { uint16_t art = 256; tell(0, 69, &art, 2); }
}
/* A phone session gives the unit a virtual Android accessory. */
static int accessory(void)
{
    glob_t g; int found = 0;
    if (!glob("/sys/bus/usb/devices/*/idVendor", 0, 0, &g))
        for (size_t i = 0; i < g.gl_pathc; i++) {
            char b[8] = {0}; int f = open(g.gl_pathv[i], O_RDONLY | O_CLOEXEC);
            if (f >= 0) { if (read(f, b, 7) > 3 && !memcmp(b, "18d1", 4)) found = 1; close(f); }
        }
    globfree(&g); return found;
}
static void start(void)
{
    struct sockaddr_un u = {.sun_family = AF_UNIX, .sun_path = PATH}; unlink(PATH);
    int l = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0); bind(l, (void *)&u, sizeof u); listen(l, 1);
    child = fork();
    if (!child) {
        setenv("LD_PRELOAD", "/emu/aap-media.so", 1);
        execl(PROGRAM, "aap_manager", PATH, (char *)0); _exit(127);
    }
    struct pollfd p = {l, POLLIN, 0};
    if (poll(&p, 1, 15000) == 1) manager = accept4(l, 0, 0, SOCK_CLOEXEC);
    close(l); printf("AAPHOST Pioneer's Android Auto program %s\n", manager < 0 ? "did not connect" : "started");
    if (manager >= 0) settings();
}
static void stop(void)
{
    if (manager >= 0) close(manager);
    manager = -1; if (child > 0) { kill(child, SIGKILL); waitpid(child, 0, 0); } child = 0; report(AWAY);
}
static void event(const unsigned char *m, unsigned n)
{
    const unsigned char *d = m + 4;
    printf("AAPHOST event %#x", m[1]); for (unsigned i = 0; i < n && i < 16; i++) printf(" %02x", d[i]); putchar('\n');
    switch (m[1]) {
    case 3: { uint8_t a[8] = {d[0]}; memcpy(a + 4, d + 4, 4); tell(0xff, 3, a, 8); break; }
    case 0x0b: words(10, 0); break;
    case 0x17: report(CONNECTED); break;
    case 0x18: case 0x19: report(AWAY); break;
    case 0x1a: bytes(19, d[0]); break;
    case 0x1b: { uint8_t a[4] = {d[0] == 9 ? 4 : d[0] == 1 ? 1 : 2, 0, d[2], d[3]}; tell(0, 17, a, 4); break; }
    case 0x4f: report(SHOWN); break;
    case 0x50: report(CONNECTED); break;
    case 0x51: bytes(78, d[0]); if (d[0] == 1) report(CONNECTED); break; /* 1 car, 2 phone */
    }
}
/* The program drops these until the phone has asked for the sensor. */
static void car(void) { words(51, 0); bytes(45, 1); bytes(48, 0); } /* unrestricted, parked, day */
static int whole(int fd, void *p, int n) { return recv(fd, p, n, MSG_WAITALL) == n; }
int main(int c, char **v)
{
    if (c < 3) return 2;
    if (c > 3) bluetooth = v[3];
    setvbuf(stdout, 0, _IONBF, 0); signal(SIGPIPE, SIG_IGN); unsigned char b[1024]; time_t next = 0; time_t told = 0; int running = 0;
    for (;;) {
        if (manager < 0) { running = 0; stop(); if (time(0) >= next) { next = time(0) + 2; start(); } }
        /* The emulator has no device manager to announce USB devices, and the
         * program searches the bus only when its session starts. So start it
         * when the phone is there, and prepare a fresh one when it leaves. */
        if (manager >= 0 && running != accessory()) {
            if (!running) { puts("AAPHOST phone is on the virtual USB port, starting Android Auto"); tell(0, 70, 0, 0); running = 1; }
            else { puts("AAPHOST phone left"); stop(); continue; }
        }
        if (screen < 0) {
            struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(atoi(v[2]))}; int one = 1;
            inet_pton(AF_INET, v[1], &a.sin_addr); screen = socket(AF_INET, SOCK_STREAM | SOCK_CLOEXEC, 0);
            setsockopt(screen, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one);
            if (connect(screen, (void *)&a, sizeof a)) { close(screen); screen = -1; } else report(state);
        }
        if (manager >= 0 && state != AWAY && time(0) != told) { told = time(0); car(); }
        struct pollfd p[2] = {{manager, POLLIN, 0}, {screen, POLLIN, 0}};
        if (poll(p, 2, 200) <= 0) continue;
        if (p[0].revents) {
            unsigned n = 0; memset(b, 0, 4);
            if (!whole(manager, b, 4) || (n = b[2] | b[3] << 8) > 1000 || (n && !whole(manager, b + 4, n))) { int st = 0; printf("AAPHOST Pioneer's Android Auto program stopped (revents %x, message %02x%02x%02x%02x, size %u, exited %d %x)\n", p[0].revents, b[0], b[1], b[2], b[3], n, waitpid(child, &st, WNOHANG), st); stop(); }
            else { memset(b + 4 + n, 0, 16); event(b, n); }
        }
        if (p[1].revents) {
            uint32_t a[3];
            if (!whole(screen, b, 8) || b[4] != 12 || !whole(screen, a, 12)) { close(screen); screen = -1; }
            else if (b[0] == TOUCH) words(32, 1, 0, a[1], a[2], 0, 0, 0, a[0], 0);
            else if (b[0] == SCREEN) { bytes(77, a[0] ? 2 : 1); if (!a[0]) report(CONNECTED); }
        }
    }
}
