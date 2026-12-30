/* Private, bounded Linux IPC. No filesystem/symlink handling. Authentication
 * uses the kernel's peer credentials at both ends. */
#ifndef AVH_VOLUME_SOCKET_H
#define AVH_VOLUME_SOCKET_H
#include "avh_phone_volume.h"
#if defined(__arm__) && !defined(AVH_DAP_USE_SYSROOT)
struct sockaddr;
extern int socket(int, int, int);
extern int connect(int, const struct sockaddr *, unsigned);
extern int bind(int, const struct sockaddr *, unsigned);
extern int listen(int, int);
extern int accept4(int, struct sockaddr *, unsigned *, int);
extern int getsockopt(int, int, int, void *, unsigned *);
extern unsigned geteuid(void);
extern long send(int, const void *, size_t, int);
#define SOCK_SEQPACKET 5
#define SO_PEERCRED 17
#define SOL_SOCKET 1
#else
#include <sys/socket.h>
#endif
#ifndef AVH_VOLUME_NAME
#define AVH_VOLUME_NAME "avh.volume.v1"
#endif
static const struct {
    unsigned short family;
    char name[1 + sizeof(AVH_VOLUME_NAME)];
} volume_addr = {1, "\0" AVH_VOLUME_NAME};
#define VOL_ADDR ((const struct sockaddr *)&volume_addr)
static int volume_peer(int fd) {
    struct { int pid; unsigned uid, gid; } cred;
    unsigned n = sizeof cred;
    return !getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &cred, &n) &&
           n == sizeof cred && cred.uid == geteuid();
}
static inline void volume_forward(const uint8_t *p) {
    int fd = socket(1, SOCK_SEQPACKET | O_CLOEXEC | O_NONBLOCK, 0);
    if (fd < 0) return;
    if (!connect(fd, VOL_ADDR, sizeof volume_addr) && volume_peer(fd))
        (void)send(fd, p, VOL_LENGTH, 0x4000 /* MSG_NOSIGNAL */);
    close(fd);
}
#endif
