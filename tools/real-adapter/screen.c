/*
 * The unit's screen and speakers for Android Auto, on this computer.
 * aap-media.c sends the phone's H.264 picture and PCM sound here, and
 * aap-host.c the session state. Nothing is stored or sent elsewhere.
 * Usage: screen <tcp port> <shared picture file>
 */
#include "screen.h"
#include <SDL2/SDL.h>
#include <arpa/inet.h>
#include <fcntl.h>
#include <libavcodec/avcodec.h>
#include <libswscale/swscale.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <signal.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <unistd.h>
enum { VIDEO = 1, SOUND, SOUND_OPEN, SOUND_CLOSE, STATE = 10, TOUCH = 20, SCREEN = 21 };
static struct avh_screen *out;
static AVCodecContext *video;
static struct SwsContext *scale;
static AVFrame *picture;
static AVPacket *packet;
static struct sound { SDL_AudioDeviceID id; unsigned rate, channels, read, held, since; bool playing; int16_t *ring; } sound[256];
static unsigned long frames; static bool first = true;
static unsigned gaps, skipped, latest, cuts; // since the last report

static void decode(uint8_t *data, int size)
{
    // FFmpeg reads a little past the end, so the buffer has zeroed padding.
    memset(data + size, 0, AV_INPUT_BUFFER_PADDING_SIZE);
    packet->data = data; packet->size = size;
    avcodec_send_packet(video, packet); // parameter sets alone give no picture
    while (!avcodec_receive_frame(video, picture)) {
        uint32_t next = out->frame + 1;
        uint8_t *to[1] = {(uint8_t *)out->pixels[next & 1]}; int stride[1] = {SCREEN_W * 4};
        scale = sws_getCachedContext(scale, picture->width, picture->height, picture->format,
            SCREEN_W, SCREEN_H, AV_PIX_FMT_BGRA, SWS_FAST_BILINEAR, 0, 0, 0);
        if (!scale) continue;
        frames++; if (first) printf("first picture, %dx%d\n", picture->width, picture->height);
        first = false; sws_scale(scale, (const uint8_t *const *)picture->data, picture->linesize, 0, picture->height, to, stride);
        __atomic_store_n(&out->frame, next, __ATOMIC_RELEASE);
    }
}
// Sound is kept 60 to 120 ms behind the phone, close to the picture. A stall
// delivers a pile of sound at once. Without the limits it would stay late.
// "read" and "held" count samples of all channels in a ring of one second.
static void SDLCALL speaker(void *user, uint8_t *to, int size)
{
    struct sound *s = user; int16_t *o = (int16_t *)to; unsigned n = size / 2, room = s->rate * s->channels;
    memset(to, 0, size);
    if (!s->playing && s->held < room * 60 / 1000) return;
    if (s->playing && s->held < n) gaps++;
    s->playing = s->held >= n;
    if (n > s->held) n = s->held;
    for (unsigned i = 0; i < n; i++) o[i] = s->ring[(s->read + i) % room];
    s->read = (s->read + n) % room; s->held -= n;
}
static void close_sound(int i)
{
    if (sound[i].id) SDL_CloseAudioDevice(sound[i].id);
    free(sound[i].ring); memset(&sound[i], 0, sizeof sound[i]);
}
static void open_sound(int i, const uint32_t *v)
{
    struct sound *s = &sound[i]; close_sound(i);
    if (v[2] != 16 || !v[0] || v[0] > 96000 || !v[1] || v[1] > 2 || !(s->ring = calloc(v[0] * v[1], 2))) return;
    s->rate = v[0]; s->channels = v[1];
    SDL_AudioSpec want = {.freq = v[0], .channels = v[1], .format = AUDIO_S16SYS, .samples = v[0] / 100, .callback = speaker, .userdata = s};
    s->id = SDL_OpenAudioDevice(0, 0, &want, 0, 0); if (s->id) SDL_PauseAudioDevice(s->id, 0);
    printf("sound %d: %u Hz, %u channel(s)%s%s\n", i, v[0], v[1], s->id ? "" : ": ", s->id ? "" : SDL_GetError());
}
// Late sound: drop 8 to 20 ms where the wave repeats, and blend the join. Unlike
// playing faster, this keeps the pitch.
static void shorten(struct sound *s)
{
    enum { MOST = 96000 / 1000 * 30 };
    unsigned c = s->channels, room = s->rate * c, ms = s->rate / 1000, blend = 10 * ms, all = blend + 20 * ms, drop = 20 * ms;
    static float mono[MOST]; double best = -2;
    if (all > MOST || s->held < all * c) return;
    unsigned at = s->read + s->held - all * c;
#define SAMPLE(frame, channel) s->ring[(at + (frame) * c + (channel)) % room]
    for (unsigned k = 0; k < all; k++) { mono[k] = 0; for (unsigned j = 0; j < c; j++) mono[k] += SAMPLE(k, j); }
    for (unsigned lag = 8 * ms; lag <= 20 * ms; lag += 2) {
        double xy = 0, xx = 1, yy = 1;
        for (unsigned k = 0; k < blend; k += 4) { float x = mono[k], y = mono[k + lag]; xy += x * y; xx += x * x; yy += y * y; }
        double like = xy / SDL_sqrt(xx * yy);
        if (like > best) { best = like; drop = lag; }
    }
    for (unsigned k = 0; k + drop < all; k++) for (unsigned j = 0; j < c; j++) {
        int x = SAMPLE(k, j), y = SAMPLE(k + drop, j);
        SAMPLE(k, j) = k < blend ? x + (y - x) * (int)k / (int)blend : y;
    }
#undef SAMPLE
    s->held -= drop * c;
}
static void play(int i, const void *data, int size)
{
    struct sound *s = &sound[i]; const int16_t *from = data; if (!s->id) return;
    unsigned room = s->rate * s->channels, n = size / 2, ms = room / 1000;
    SDL_LockAudioDevice(s->id);
    for (unsigned k = 0; k < n; k++) {
        if (s->held == room) { s->read = (s->read + 1) % room; s->held--; }
        s->ring[(s->read + s->held++) % room] = from[k];
    }
    if (s->held > 400 * ms) { unsigned late = (s->held - 90 * ms) / s->channels * s->channels; s->read = (s->read + late) % room; s->held -= late; skipped += late / ms; }
    // At most ten times a second, and not for the lumps in which sound arrives.
    if (s->held < 150 * ms) s->since = SDL_GetTicks() + 300;
    else if (SDL_TICKS_PASSED(SDL_GetTicks(), s->since)) { shorten(s); cuts++; s->since = SDL_GetTicks() + 100; }
    if (s->held / ms > latest) latest = s->held / ms;
    SDL_UnlockAudioDevice(s->id);
}

struct peer { int fd; unsigned have, room; uint8_t *data; bool host; };
// One chunk of whatever arrived, then every complete message in it.
static bool take(struct peer *p)
{
    if (p->room - p->have < 65536) { p->room = p->room ? p->room * 2 : 262144; if (p->room > 16 << 20 || !(p->data = realloc(p->data, p->room + AV_INPUT_BUFFER_PADDING_SIZE))) return false; }
    ssize_t n = recv(p->fd, p->data + p->have, p->room - p->have, 0);
    if (n <= 0) return false;
    p->have += n; unsigned at = 0;
    while (p->have - at >= 8) {
        uint8_t *m = p->data + at; uint32_t size; memcpy(&size, m + 4, 4);
        if (size > 4 << 20) return false;
        if (p->have - at - 8 < size) break;
        uint32_t v[3]; if (size >= 12) memcpy(v, m + 8, 12); else if (size >= 4) memcpy(v, m + 8, 4);
        switch (m[0]) {
        case VIDEO: {
            uint8_t keep[AV_INPUT_BUFFER_PADDING_SIZE]; memcpy(keep, m + 8 + size, sizeof keep);
            decode(m + 8, size); memcpy(m + 8 + size, keep, sizeof keep); break; }
        case SOUND: play(m[1], m + 8, size); break;
        case SOUND_OPEN: if (size == 12) open_sound(m[1], v); break;
        case SOUND_CLOSE: close_sound(m[1]); break;
        case STATE: if (size != 4) break;
            p->host = true;
            if (out->state != v[0]) printf("Android Auto %s\n", v[0] == SCREEN_SHOWN ? "on screen" : v[0] ? "connected" : "not connected");
            if (!v[0]) { avcodec_flush_buffers(video); first = true; }
            __atomic_store_n(&out->state, v[0], __ATOMIC_RELEASE); break;
        }
        at += 8 + size;
    }
    memmove(p->data, p->data + at, p->have -= at);
    return true;
}
int main(int c, char **v)
{
    if (c != 3) return 2;
    setvbuf(stdout, 0, _IOLBF, 0); signal(SIGPIPE, SIG_IGN); av_log_set_level(AV_LOG_ERROR);
    int f = open(v[2], O_RDWR | O_CREAT | O_TRUNC, 0600), one = 1, l = socket(AF_INET, SOCK_STREAM, 0);
    if (f < 0 || ftruncate(f, sizeof *out) || (out = mmap(0, sizeof *out, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0)) == MAP_FAILED) { perror(v[2]); return 1; }
    close(f);
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(atoi(v[1])), .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    setsockopt(l, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
    if (bind(l, (void *)&a, sizeof a) || listen(l, 8)) { perror("screen port"); return 1; }
    const AVCodec *codec = avcodec_find_decoder(AV_CODEC_ID_H264);
    if (!codec || !(video = avcodec_alloc_context3(codec))) { puts("no H.264 decoder"); return 1; }
    video->flags |= AV_CODEC_FLAG_LOW_DELAY; video->thread_count = 1;
    picture = av_frame_alloc(); packet = av_packet_alloc();
    if (!picture || !packet || avcodec_open2(video, codec, 0)) { puts("H.264 decoder failed"); return 1; }
    if (SDL_Init(SDL_INIT_AUDIO)) printf("no sound: %s\n", SDL_GetError());
    signal(SIGINT, SIG_DFL); signal(SIGTERM, SIG_DFL);
    out->magic = SCREEN_MAGIC; puts("screen ready");
    struct peer peer[8] = {0}; uint32_t seen = 0, tick = SDL_GetTicks(), second = tick; unsigned long before = 0, last = 0, best = 0;
    for (int i = 0; i < 8; i++) peer[i].fd = -1;
    for (;;) {
        struct pollfd p[9] = {{l, POLLIN, 0}};
        for (int i = 0; i < 8; i++) p[i + 1] = (struct pollfd){peer[i].fd, POLLIN, 0};
        if (poll(p, 9, 8) < 0) continue;
        for (int i = 0; i < 8; i++) if (p[i + 1].revents && !take(&peer[i])) {
            if (peer[i].host) out->state = SCREEN_AWAY;
            close(peer[i].fd); free(peer[i].data); peer[i] = (struct peer){.fd = -1};
        }
        if (p[0].revents) {
            int n = accept(l, 0, 0), i = 0; setsockopt(n, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one);
            while (i < 8 && peer[i].fd >= 0) i++;
            if (i < 8) peer[i].fd = n; else close(n);
        }
        uint32_t head = __atomic_load_n(&out->head, __ATOMIC_ACQUIRE);
        if (head - seen > 64) seen = head - 64;
        for (; seen != head; seen++) {
            uint32_t m[5] = {TOUCH, 12, out->input[seen % 64].action, out->input[seen % 64].x, out->input[seen % 64].y};
            if (m[2] >= SHOW) { m[0] = SCREEN; m[2] = m[2] == SHOW; }
            for (int i = 0; i < 8; i++) if (peer[i].host) send(peer[i].fd, m, sizeof m, MSG_NOSIGNAL);
        }
        if (SDL_GetTicks() - second >= 1000) {
            if (frames - last > best) best = frames - last;
            last = frames; second = SDL_GetTicks();
        }
        if (SDL_GetTicks() - tick >= 10000) {
            if (frames > before) printf("%.1f pictures/s, busiest second %lu, sound up to %u ms behind, %u gaps, %u cuts, %u ms skipped\n", (frames - before) / 10.0, best, latest, gaps, cuts, skipped);
            before = frames; best = 0; gaps = cuts = skipped = latest = 0; tick = SDL_GetTicks();
        }
    }
}
