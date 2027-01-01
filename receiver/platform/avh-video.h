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
/* The original entry points select 30 fps. A Material owner with a sink
 * that accepts 60 fps may choose it before starting the pipeline. No LCD
 * settings or phone stream parameters are changed. */
int avh_video_configure_fps(struct _GstAppSrc *source, unsigned stride, unsigned fps);
/* Call RESUME only after receiving display focus. x and y are native UI
 * coordinates. Timestamp is the pipeline running time in nanoseconds.
 * 1 frame sent, 0 no redraw, -1 invalid, -2 retry after queue drains,
 * -3 unavailable, -4 GStreamer failure. Drop visibility immediately on
 * a priority event. Never wait for this function to hide the layer.
 * SUSPEND/CLOSE also work with a null source after the sink is detached. */
int avh_video_send(struct _GstAppSrc *source, unsigned event,
                   uint16_t x, uint16_t y, uint64_t timestamp_ns);

/* Zero-initialize once per owner. Same contract as avh_video_send.
 * RESUME negotiates read-only shared frames on kernels supporting seals.
 * Always clear on error/teardown, even if the owner cannot send CLOSE.
 * Keep this library loaded until the pipeline releases all frames.
 * Downstream may retain up to three buffers. A full pool returns -2 before
 * accepting another edit. CLOSE and SUSPEND never need a free buffer. */
struct avh_video_session {
    void *private_mapping;
    int private_fd;
    void *private_pool[3];
};
int avh_video_session_send(struct avh_video_session *session,
                           struct _GstAppSrc *source, unsigned event,
                           uint16_t x, uint16_t y, uint64_t timestamp_ns);
void avh_video_session_clear(struct avh_video_session *session);

/* H.264 for a projection owner with a separate, exclusive video grant.
 * The stock ScreenStream and aap_manager already own their decoders.
 * Never start a competing pipeline or pass USB/Bluetooth packets here.
 * Call after gst_init, with the stock Bellagio registry and plug-ins.
 * 800 or 840 pixels wide, fixed height 480, 30 or 60 frames per second.
 * Capabilities indicate available formats and device prerequisites. They
 * make no promise of throughput, access to a free VPU context or video. */
enum avh_h264_capability {
    AVH_H264_PARSER = 1,
    AVH_H264_OMX = 2,
    AVH_H264_UYVY_SINK = 4,
    AVH_H264_VPU = 8
};
unsigned avh_h264_probe(unsigned width, unsigned fps);
/* After focus is granted, provide a dedicated stopped GstBin containing
 * an unlinked omx_videosink. Returns NULL if unavailable. The returned
 * appsrc is borrowed. The owner sets PLAYING and monitors its bus and
 * decoded output. Revoke visibility immediately on priority events (such
 * as reverse or a call), stop submissions, set the bin to NULL and release
 * it. Recreate the graph on resume, a bus error or a format change. */
struct _GstAppSrc *avh_h264_connect(struct _GstBin *bin,
                                   struct _GstElement *granted_sink,
                                   unsigned width, unsigned fps);
/* Submit one complete low-delay Annex B access unit, up to 512 KiB.
 * Begin with SPS, PPS and IDR together. Supply increasing pipeline times.
 * 1 queued, -1 invalid, -2 retry the same AU after the queue drains,
 * -3 source is stopped or changing state, -4 GStreamer error.
 * The payload is copied. Enqueueing alone never confirms a decoded frame. */
int avh_h264_push(struct _GstAppSrc *source, const uint8_t *data,
                  uint32_t len, uint64_t timestamp_ns);

/* Example for an owner with a private pipeline, bus watch and sink grant.
 * On grant, with the layer still hidden, start the pipeline asynchronously.
 *
 *   src = avh_h264_connect(GST_BIN(pipe), sink, width, fps);
 *   if (!src || gst_element_set_state(pipe, GST_STATE_PLAYING)
 *                   == GST_STATE_CHANGE_FAILURE)
 *       goto stop;
 *
 * On the same worker, submit when appsrc reaches PLAYING. Waiting for
 * pipeline preroll before sending the first picture can stall startup.
 *
 *   rc = avh_h264_push(src, au, bytes, pts_ns);
 *   if (rc == -2 || (rc == -3 && starting))
 *       return;  // Retain this AU for a bounded retry while focus lasts.
 *   if (rc != 1)
 *       goto stop;
 *
 * Show only after decoded output is confirmed and the grant is current.
 * At stop, first hide the layer and cancel submissions, then on the worker
 * clear the borrowed src, set pipe to GST_STATE_NULL and unref pipe.
 */
#ifdef __cplusplus
}
#endif
#endif
