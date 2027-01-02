/*
 * Lend one AIC 88M80 adapter on this computer to the emulated receiver.
 * Speaks the USB/IP transfer protocol on a loopback port. It opens only the
 * adapter's own IDs, and every byte stays between the adapter and the guest.
 * Build: cc -O2 -o bridge bridge.c -lusb-1.0 -lpthread
 */
#include <arpa/inet.h>
#include <errno.h>
#include <libusb-1.0/libusb.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <pthread.h>
#include <signal.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

#define MAX_TRANSFER (256 * 1024)
struct job { struct job *next; struct libusb_transfer *t; uint32_t seq, unlink; int in; };
static const uint16_t ids[][2] = {{0x1111, 0x1111}, {0xa69c, 0x8d80}, {0xa69c, 0x8d81}};
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static struct job *jobs;
static int client = -1, gone;
static libusb_context *ctx;
static libusb_device_handle *dev;
static unsigned char kind[256];

static void note(const char *f, ...)
{
    struct timespec n; va_list a;
    clock_gettime(CLOCK_MONOTONIC, &n);
    printf("%ld.%03ld ", (long)n.tv_sec, n.tv_nsec / 1000000);
    va_start(a, f); vprintf(f, a); va_end(a); putchar('\n'); fflush(stdout);
}
static int get(void *p, size_t n)
{
    for (char *c = p; n;) { ssize_t r = read(client, c, n); if (r <= 0) return -1; c += r; n -= r; }
    return 0;
}
static void put(const void *p, size_t n)
{
    for (const char *c = p; n;) { ssize_t r = send(client, c, n, MSG_NOSIGNAL); if (r <= 0) return; c += r; n -= r; }
}
/* The adapter left. Close only our sending side: the guest then drops the
 * device at once, while serve() still answers what it had already asked. A
 * request left unanswered would freeze the guest's USB hub thread. */
static void lost(void)
{
    if (gone) return;
    gone = 1; note("adapter left the USB port");
}
static int LIBUSB_CALL left(libusb_context *c, libusb_device *d, libusb_hotplug_event e, void *u)
{
    (void)c; (void)e; (void)u;
    pthread_mutex_lock(&lock);
    if (dev && libusb_get_device(dev) == d) lost();
    pthread_mutex_unlock(&lock);
    return 0;
}
/* Callers hold the lock so that a header and its data stay together. */
static void answer(uint32_t kind_, uint32_t seq, int status, int actual, const void *data, int n)
{
    uint32_t h[12] = {htonl(kind_), htonl(seq), 0, 0, 0, htonl(status), htonl(actual)};
    put(h, sizeof h);
    if (n) put(data, n);
}
static int status_of(enum libusb_transfer_status s)
{
    switch (s) {
    case LIBUSB_TRANSFER_COMPLETED: return 0;
    case LIBUSB_TRANSFER_STALL: return -EPIPE;
    case LIBUSB_TRANSFER_OVERFLOW: return -EOVERFLOW;
    case LIBUSB_TRANSFER_NO_DEVICE: return -ESHUTDOWN;
    case LIBUSB_TRANSFER_CANCELLED: return -ECONNRESET;
    default: return -EPROTO;
    }
}
static void LIBUSB_CALL done(struct libusb_transfer *t)
{
    struct job *j = t->user_data, **p;
    int control = t->type == LIBUSB_TRANSFER_TYPE_CONTROL;
    pthread_mutex_lock(&lock);
    for (p = &jobs; *p && *p != j; p = &(*p)->next) ;
    if (*p) *p = j->next;
    if (t->status == LIBUSB_TRANSFER_NO_DEVICE) lost();
    if (t->status != LIBUSB_TRANSFER_COMPLETED && t->status != LIBUSB_TRANSFER_CANCELLED)
        note("ep %02x failed: %s", t->endpoint, libusb_error_name(-(int)t->status));
    if (j->unlink) answer(4, j->unlink, -ECONNRESET, 0, NULL, 0);
    else answer(3, j->seq, status_of(t->status), t->actual_length,
                t->buffer + (control ? 8 : 0), j->in ? t->actual_length : 0);
    pthread_mutex_unlock(&lock);
    free(t->buffer); libusb_free_transfer(t); free(j);
}
static void *events(void *stop)
{
    int closed = 0;
    while (!*(volatile int *)stop) {
        struct timeval tv = {0, 50000};
        libusb_handle_events_timeout(ctx, &tv);
        pthread_mutex_lock(&lock);
        if (gone && !jobs && !closed) { closed = 1; shutdown(client, SHUT_WR); }
        pthread_mutex_unlock(&lock);
    }
    return NULL;
}
/* These change host state, so libusb must issue them instead of raw control. */
static int managed(const unsigned char *s, int *r)
{
    int value = s[2] | s[3] << 8, index = s[4] | s[5] << 8;
    if (s[0] == 0 && s[1] == 9) { *r = 0; return 1; } /* already configured */
    if (s[0] == 1 && s[1] == 11) { *r = libusb_set_interface_alt_setting(dev, index, value); return 1; }
    if (s[0] == 2 && s[1] == 1 && !value) { *r = libusb_clear_halt(dev, index); return 1; }
    return 0;
}
static void serve(void)
{
    uint32_t h[12];
    while (!get(h, sizeof h)) {
        uint32_t cmd = ntohl(h[0]), seq = ntohl(h[1]), in = ntohl(h[3]), ep = ntohl(h[4]);
        if (cmd == 2) {
            uint32_t victim = ntohl(h[5]); struct job *j;
            pthread_mutex_lock(&lock);
            for (j = jobs; j && j->seq != victim; j = j->next) ;
            if (j) { j->unlink = seq; libusb_cancel_transfer(j->t); }
            else answer(4, seq, 0, 0, NULL, 0);
            pthread_mutex_unlock(&lock);
            continue;
        }
        uint32_t flags = ntohl(h[5]), len = ntohl(h[6]);
        unsigned char *setup = (unsigned char *)(h + 10), *buf;
        if (cmd != 1 || len > MAX_TRANSFER || ep > 15) { note("bad request"); return; }
        int off = ep ? 0 : 8, r = 0;
        if (!(buf = calloc(1, len + 8))) return;
        if (!ep) memcpy(buf, setup, 8);
        if (!in && len && get(buf + off, len)) { free(buf); return; }
        if (!ep && managed(setup, &r)) {
            pthread_mutex_lock(&lock); answer(3, seq, r ? -EPIPE : 0, 0, NULL, 0); pthread_mutex_unlock(&lock);
            free(buf); continue;
        }
        if (ep && !in && len >= 16 && buf[2] == 0x11)
            note("command %u, %u bytes", buf[8] | buf[9] << 8, len);
        struct job *j = calloc(1, sizeof *j); struct libusb_transfer *t = libusb_alloc_transfer(0);
        *j = (struct job){.t = t, .seq = seq, .in = in};
        unsigned char address = ep | (in ? 0x80 : 0);
        if (!ep) { buf[6] = len; buf[7] = len >> 8; libusb_fill_control_transfer(t, dev, buf, done, j, 5000); }
        else if (kind[address] == LIBUSB_TRANSFER_TYPE_INTERRUPT) libusb_fill_interrupt_transfer(t, dev, address, buf, len, done, j, 0);
        else libusb_fill_bulk_transfer(t, dev, address, buf, len, done, j, 0);
        if (ep && !in && flags & 0x40) t->flags |= LIBUSB_TRANSFER_ADD_ZERO_PACKET;
        pthread_mutex_lock(&lock);
        j->next = jobs; jobs = j;
        if (kind[address] == LIBUSB_TRANSFER_TYPE_ISOCHRONOUS && ep) r = LIBUSB_ERROR_NOT_SUPPORTED;
        else r = libusb_submit_transfer(t);
        if (r) {
            note("submit ep %02x: %s", address, libusb_error_name(r));
            jobs = j->next; answer(3, seq, r == LIBUSB_ERROR_NO_DEVICE ? -ESHUTDOWN : -EPIPE, 0, NULL, 0);
            libusb_free_transfer(t); free(buf); free(j);
            if (r == LIBUSB_ERROR_NO_DEVICE) lost();
        }
        pthread_mutex_unlock(&lock);
    }
}
static int find(void)
{
    static int told;
    for (unsigned i = 0; i < 3; i++) {
        libusb_device **list; ssize_t n = libusb_get_device_list(ctx, &list);
        for (ssize_t k = 0; k < n; k++) {
            struct libusb_device_descriptor d; struct libusb_config_descriptor *c;
            if (libusb_get_device_descriptor(list[k], &d) || d.idVendor != ids[i][0] || d.idProduct != ids[i][1]) continue;
            int r = libusb_open(list[k], &dev);
            if (r) { if (!told++) note("cannot open %04x:%04x: %s", d.idVendor, d.idProduct, libusb_error_name(r)); continue; }
            unsigned char name[64] = "";
            libusb_get_string_descriptor_ascii(dev, d.iProduct, name, sizeof name);
            if (i == 0 && strcmp((char *)name, "88M80")) { libusb_close(dev); dev = NULL; continue; }
            libusb_set_auto_detach_kernel_driver(dev, 1);
            memset(kind, 0, sizeof kind);
            if (!libusb_get_active_config_descriptor(list[k], &c)) {
                for (int x = 0; x < c->bNumInterfaces; x++) {
                    r = libusb_claim_interface(dev, x);
                    if (r) note("claim %d: %s", x, libusb_error_name(r));
                    for (int a = 0; a < c->interface[x].num_altsetting; a++)
                        for (int e = 0; e < c->interface[x].altsetting[a].bNumEndpoints; e++) {
                            const struct libusb_endpoint_descriptor *p = &c->interface[x].altsetting[a].endpoint[e];
                            kind[p->bEndpointAddress] = p->bmAttributes & 3;
                        }
                }
                note("adapter %04x:%04x, %d interfaces, needs %d mA", d.idVendor, d.idProduct, c->bNumInterfaces, c->MaxPower * 2);
                libusb_free_config_descriptor(c);
            }
            int speed = libusb_get_device_speed(list[k]);
            if (speed < LIBUSB_SPEED_HIGH) {
                /* The AIC driver restarts a slow adapter, so never pass it on. */
                if (!told++) note("adapter connected too slowly (speed %d). Reseat it or use another port.", speed);
                libusb_close(dev); dev = NULL; continue;
            }
            libusb_free_device_list(list, 1); told = 0;
            return 3;
        }
        libusb_free_device_list(list, 1);
    }
    return 0;
}
int main(int argc, char **argv)
{
    int port = argc > 1 ? atoi(argv[1]) : 3241, one = 1, s = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(port), .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    signal(SIGPIPE, SIG_IGN);
    setsockopt(s, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
    if (libusb_init(&ctx) || bind(s, (void *)&a, sizeof a) || listen(s, 1)) { perror("bridge"); return 1; }
    if (!libusb_has_capability(LIBUSB_CAP_HAS_HOTPLUG) ||
        libusb_hotplug_register_callback(ctx, LIBUSB_HOTPLUG_EVENT_DEVICE_LEFT, 0, LIBUSB_HOTPLUG_MATCH_ANY,
                                         LIBUSB_HOTPLUG_MATCH_ANY, LIBUSB_HOTPLUG_MATCH_ANY, left, NULL, NULL))
        note("this computer cannot report unplugging; the emulator may react late");
    note("waiting for the emulator on 127.0.0.1:%d", port);
    while ((client = accept(s, NULL, NULL)) >= 0) {
        setsockopt(client, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one);
        int speed, stop = 0; char c; pthread_t th;
        while (!(speed = find()) && recv(client, &c, 1, MSG_DONTWAIT | MSG_PEEK) < 0) usleep(200000);
        if (speed) {
            uint32_t hello[2] = {htonl(0x41564831), htonl(speed)};
            gone = 0; put(hello, sizeof hello);
            pthread_create(&th, NULL, events, &stop);
            serve();
            pthread_mutex_lock(&lock);
            for (struct job *j = jobs; j; j = j->next) libusb_cancel_transfer(j->t);
            pthread_mutex_unlock(&lock);
            for (int i = 0; jobs && i < 50; i++) usleep(50000);
            stop = 1; pthread_join(th, NULL);
            libusb_close(dev); dev = NULL; note("adapter released");
        }
        close(client);
    }
}
