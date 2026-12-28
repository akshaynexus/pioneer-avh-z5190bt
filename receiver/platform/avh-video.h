/* AVH 8.11 ARM, GStreamer 0.10. The existing display owner controls
 * visibility and touch routing. Calls are synchronous on one video worker.
 * Source lifetime, bus errors and returning focus belong to that owner.
 */
#ifndef AVH_VIDEO_H
#define AVH_VIDEO_H
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
struct _GstAppSrc;
struct _GstBin;
struct _GstElement;
/* Given a stopped bin containing the assigned video sink, add and link
 * Material's source. The result belongs to the bin. A null result means
 * unavailable. The owner retains full control of playback and visibility. */
struct _GstAppSrc *avh_video_connect(struct _GstBin *bin,
                                    struct _GstElement *granted_sink,
                                    unsigned stride);
enum avh_video_event {
    AVH_POLL, AVH_DOWN, AVH_MOVE, AVH_UP, AVH_CANCEL,
    AVH_SUSPEND, AVH_RESUME, AVH_CLOSE
};
/* Prepare a dedicated GstAppSrc while stopped. The caps contain the
 * negotiated stride field, 840 in pixel units or 1680 in byte units.
 * The frame itself is always 840 x 480 packed UYVY. Returns 0 on success. */
int avh_video_configure(struct _GstAppSrc *source, unsigned stride);
/* Call RESUME only after receiving display focus. x and y are native UI
 * coordinates. Timestamp is the pipeline running time in nanoseconds.
 * 1 frame sent, 0 no redraw, -1 invalid, -2 retry after queue drains,
 * -3 unavailable, -4 GStreamer failure. Drop visibility immediately on
 * a priority event. Never wait for this function to hide the layer.
 * SUSPEND/CLOSE also work with a null source after the sink is detached. */
int avh_video_send(struct _GstAppSrc *source, unsigned event,
                   uint16_t x, uint16_t y, uint64_t timestamp_ns);
#ifdef __cplusplus
}
#endif
#endif
