/* Bridge -> avh-prefsd. Same private abstract-socket and peer-credential
 * rules as the phone volume channel. */
#ifndef AVH_PREFS_SOCKET_H
#define AVH_PREFS_SOCKET_H
#include "avh_volume_socket.h"
#include "avh_prefs_protocol.h"
#ifndef AVH_PREFS_NAME
#define AVH_PREFS_NAME "avh.prefs.v1"
#endif
static const struct {
    unsigned short family;
    char name[1 + sizeof(AVH_PREFS_NAME)];
} prefs_addr = {1, "\0" AVH_PREFS_NAME};
#define PREFS_ADDR ((const struct sockaddr *)&prefs_addr)

/* A whole ISC frame as funcmng reads it: 5a a5, message bytes, total. */
static inline int prefs_frame(const uint8_t *p, int n) {
    return n >= 8 + PREFS_SHORT && n <= 8 + PREFS_LONG && p[0] == 0x5a && p[1] == 0xa5 &&
           !p[2] && !p[3] && p[4] == 0xd4 && !p[5] && p[6] == n && !p[7] &&
           prefs_magic(p + 8);
}
/* Never blocks funcmng. A lost request is retried by the controller. */
static inline void prefs_forward(const uint8_t *p, int n) {
    int fd = socket(1, SOCK_SEQPACKET | O_CLOEXEC | O_NONBLOCK, 0);
    if (fd < 0) return;
    if (!connect(fd, PREFS_ADDR, sizeof prefs_addr) && volume_peer(fd))
        (void)send(fd, p, (size_t)n, 0x4000 /* MSG_NOSIGNAL */);
    close(fd);
}
#endif
