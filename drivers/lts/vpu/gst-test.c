// SPDX-License-Identifier: GPL-2.0-only
/* Capture the 8.11 parser's output on the real decoder pad and verify
 * hardware-unavailable recovery and an independent ARM software decode.
 */
#include "omx-vm.h"
#include "avc-panel.h"

typedef unsigned long long u64;
enum {
	NULL_STATE = 1, READY, PAUSED, PLAYING, SUCCESS = 1,
	EOS = 1, ERROR = 2,
	VERSION = 15, SEQ_INIT = 1, READ_PTR = 0x120, WRITE_PTR = 0x124,
	SEQ_SUCCESS = 0x1c0,
};
#define CAPS(rate) "video/x-h264,stream-format=(string)byte-stream,alignment=(string)au," \
	"width=(int)840,height=(int)480,framerate=(fraction)" #rate "/1"
#define PIPELINE(rate) "appsrc name=source format=time ! queue ! h264parse ! " \
	"video/x-h264,framerate=(fraction)" #rate "/1 ! omx_h264dec name=decoder ! " \
	"appsink sync=false async=false"

/* Prefixes of the GStreamer 0.10 ARM objects. */
struct gst_buffer {
	u32 mini[4];
	unsigned char *data;
	u32 bytes;
	u64 pts, duration;
};
struct gst_message {
	u32 mini[4], lock, cond, type;
};
extern void gst_init(int *, char ***), gst_deinit(void);
extern void g_object_set(void *, const char *, ...), g_object_get(void *, const char *, ...);
extern void *gst_parse_launch(const char *, void **), *gst_bin_get_by_name(void *, const char *);
extern void gst_object_unref(void *), gst_caps_unref(void *), gst_mini_object_unref(void *);
extern int gst_element_set_state(void *, int), gst_element_get_state(void *, int *, int *, u64);
extern void *gst_element_get_static_pad(void *, const char *), *gst_element_get_bus(void *);
extern struct gst_message *gst_bus_timed_pop_filtered(void *, u64, u32);
extern void *gst_caps_from_string(const char *), *gst_pad_get_negotiated_caps(void *);
extern int gst_caps_is_subset(void *, void *);
extern u32 gst_pad_add_buffer_probe(void *, int (*)(void *, struct gst_buffer *, void *), void *);
extern void gst_pad_remove_buffer_probe(void *, u32);
extern void gst_app_src_set_caps(void *, void *);
extern struct gst_buffer *gst_buffer_new_and_alloc(u32);
extern int gst_app_src_push_buffer(void *, struct gst_buffer *), gst_app_src_end_of_stream(void *);

static unsigned char parsed[sizeof(annex_b)], input_frame[sizeof(annex_b)];
static u32 received, frame_duration;

static int capture(void *pad, struct gst_buffer *b, void *unused)
{
	(void)pad;
	(void)unused;
	CHECK(b && b->data && b->bytes == sizeof(parsed));
	CHECK(b->pts == 1000 && b->duration == frame_duration);
	CHECK(!__atomic_load_n(&received, __ATOMIC_ACQUIRE));
	memcpy(parsed, b->data, b->bytes);
	__atomic_store_n(&received, 1, __ATOMIC_RELEASE);
	return 1; /* forward the original buffer to omx_h264dec */
}

static void set_state(void *pipeline, int target)
{
	int state, pending;

	CHECK(gst_element_set_state(pipeline, target) != 0);
	CHECK(gst_element_get_state(pipeline, &state, &pending, 3000000000ULL) == SUCCESS);
	CHECK(state == target && !pending);
}

static void wait_command(u32 command)
{
	for (u32 i = 0; i < 3000 && vdi_read_register(0, COMMAND) != command; i++)
		usleep(1000);
	CHECK(vdi_read_register(0, COMMAND) == command && vdi_read_register(0, BUSY) == 1);
}

static void reject_sequence(void)
{
	const unsigned char *ring;
	u32 start;
	int fd;

	/* The component queries the version before opening its decoder.
	 * Acknowledge the request with the firmware version still unavailable.
	 */
	wait_command(VERSION);
	CHECK(!vdi_read_register(0, SEQ_SUCCESS));
	vdi_write_register(0, BUSY, 0);
	wait_command(SEQ_INIT);
	CHECK(__atomic_load_n(&received, __ATOMIC_ACQUIRE));
	CHECK(!memcmp(parsed, input_frame, sizeof(parsed)));
	start = vdi_read_register(0, READ_PTR);
	CHECK(vdi_read_register(0, WRITE_PTR) - start == 1024);
	ring = omx_ring(start, 1024);
	CHECK(!memcmp(ring, parsed, sizeof(parsed)));
	for (u32 i = sizeof(parsed); i < 1024; i++)
		CHECK(!ring[i]);
	/* No success bit, dimensions, frames or output pixels are supplied. */
	CHECK(!vdi_read_register(0, SEQ_SUCCESS));
	vdi_write_register(0, BUSY, 0);
	vdi_write_register(0, REASON, 1U << SEQ_INIT);
	vdi_write_register(0, STATUS, 1);
	fd = open64("/sys/class/misc/vpu/vm_irq", 1);
	CHECK(fd >= 0 && write(fd, "1", 1) == 1 && !close(fd));
}

static void run_pipeline(u32 fps)
{
	struct gst_buffer *b;
	struct gst_message *msg;
	void *pipeline, *error = 0, *src, *decoder, *pad, *bus, *caps, *parsed_caps;
	u32 probe, reorder = 0, resolution = 0;

	/* Match the screen-stream caller's queue and low-delay controls.
	 * Use a guest-only sink so this test never takes display ownership.
	 */
	pipeline = gst_parse_launch(fps == 60 ? PIPELINE(60) : PIPELINE(30), &error);
	CHECK(pipeline && !error);
	src = gst_bin_get_by_name(pipeline, "source");
	decoder = gst_bin_get_by_name(pipeline, "decoder");
	bus = gst_element_get_bus(pipeline);
	CHECK(src && decoder && bus);
	pad = gst_element_get_static_pad(decoder, "sink");
	CHECK(pad);
	probe = gst_pad_add_buffer_probe(pad, capture, 0);
	CHECK(probe);
	caps = gst_caps_from_string(fps == 60 ? CAPS(60) : CAPS(30));
	CHECK(caps);
	gst_app_src_set_caps(src, caps);
	gst_caps_unref(caps);
	g_object_set(decoder, "reorder-disable", 1U, (void *)0);
	set_state(pipeline, READY);
	omx_boot_check();
	g_object_set(decoder, "resolution-size", (840U << 16) | 480U, (void *)0);
	g_object_get(decoder, "reorder-disable", &reorder, "resolution-size", &resolution, (void *)0);
	CHECK(reorder == 1 && resolution == ((840U << 16) | 480U));
	set_state(pipeline, PAUSED);
	set_state(pipeline, PLAYING);
	b = gst_buffer_new_and_alloc(sizeof(annex_b));
	CHECK(b && b->data && b->bytes == sizeof(annex_b));
	memcpy(b->data, input_frame, sizeof(input_frame));
	b->pts = 1000;
	b->duration = frame_duration;
	CHECK(!gst_app_src_push_buffer(src, b));
	CHECK(!gst_app_src_end_of_stream(src));
	reject_sequence();

	msg = gst_bus_timed_pop_filtered(bus, 3000000000ULL, EOS | ERROR);
	CHECK(msg && msg->type == EOS);
	gst_mini_object_unref(msg);
	CHECK(!vdi_read_register(0, BUSY) && !vdi_read_register(0, REASON));
	CHECK(vdi_read_register(0, COMMAND) == SEQ_INIT);
	vdi_write_register(0, STATUS, 0);
	caps = gst_pad_get_negotiated_caps(pad);
	parsed_caps = gst_caps_from_string(fps == 60 ? CAPS(60) ",parsed=(boolean)true" :
						       CAPS(30) ",parsed=(boolean)true");
	CHECK(caps && parsed_caps && gst_caps_is_subset(caps, parsed_caps));
	gst_caps_unref(caps);
	gst_caps_unref(parsed_caps);
	gst_pad_remove_buffer_probe(pad, probe);
	gst_object_unref(pad);
	gst_object_unref(decoder);
	gst_object_unref(src);
	gst_object_unref(bus);
	set_state(pipeline, NULL_STATE);
	gst_object_unref(pipeline);
}

/* The existing FFmpeg sink computes Adler-32 over visible Y, U, V in order.
 * Compare against the source planes, including the cropped right edge.
 */
static void check_pixels(void)
{
	static const char expected[] = "AVH-VIDEO width=840 height=480 frames=1 adler32=519c4570\n";
	extern int pipe(int *), dup2(int, int), execve(const char *, char *const *, char *const *);
	char *args[] = { "/bin/avh-video-sink", "--check", 0 };
	char *env[] = { 0 };
	char text[sizeof(expected)];
	int input[2], output[2], child, status;
	u32 bytes = 0;

	CHECK(!pipe(input) && !pipe(output));
	CHECK(write(input[1], parsed, sizeof(parsed)) == sizeof(parsed));
	CHECK(!close(input[1]));
	child = fork();
	CHECK(child >= 0);
	if (!child) {
		if (dup2(input[0], 0) != 0 || dup2(output[1], 2) != 2)
			_exit(1);
		close(input[0]);
		close(output[0]);
		close(output[1]);
		execve(args[0], args, env);
		_exit(1);
	}
	CHECK(!close(input[0]) && !close(output[1]));
	while (bytes < sizeof(text)) {
		int n = read(output[0], text + bytes, sizeof(text) - bytes);

		CHECK(n >= 0);
		if (!n)
			break;
		bytes += n;
	}
	CHECK(!close(output[0]));
	CHECK(waitpid(child, &status, 0) == child && !status);
	CHECK(bytes == sizeof(expected) - 1 && !memcmp(text, expected, bytes));
	CHECK(write(1, text, bytes) == (int)bytes);
}

static void run_profile(u32 fps)
{
	struct buffer spare = { .size = 0x90000 };

	omx_vm_init();
	frame_duration = fps == 60 ? 1000000000U / 60 : 1000000000U / 30;
	memcpy(input_frame, annex_b, sizeof(input_frame));
	/* Independently encoded 30 and 60 fps fixtures differ only in this
	 * SPS timing byte. Both describe the same cropped 840 x 480 picture.
	 */
	if (fps == 60)
		input_frame[24] = 0xf1;
	CHECK(!setenv("GST_REGISTRY", "/vpu-omx/gst-registry", 1));
	CHECK(!setenv("GST_REGISTRY_FORK", "no", 1));
	CHECK(!setenv("GST_PLUGIN_SYSTEM_PATH", "/vpu-omx/plugins", 1));
	CHECK(!setenv("HOME", "/vpu-omx", 1));
	CHECK(!setenv("G_DEBUG", "fatal-criticals", 1));
	omx_boot_start();
	gst_init(0, 0);
	run_pipeline(fps);
	gst_deinit();
	CHECK(!vdi_allocate_dma_memory(0, &spare));
	vdi_free_dma_memory(0, &spare);
	omx_vm_release();
	check_pixels();
	if (fps == 60)
		SAY("AVH-VPU negotiated 840x480 60/1, reorder disabled, one software frame");
	else
		SAY("AVH-VPU negotiated 840x480 30/1, reorder disabled, one software frame");
}

void _start(void)
{
	/* Give each pipeline a fresh GStreamer and Bellagio lifecycle. */
	int child = fork(), status;

	CHECK(child >= 0);
	if (!child) {
		run_profile(30);
		_exit(0);
	}
	CHECK(waitpid(child, &status, 0) == child && !status);
	run_profile(60);
	SAY("AVH-VPU-GST-PASS");
	SAY("AVH-VPU-SOFTWARE-PASS");
	_exit(0);
}
