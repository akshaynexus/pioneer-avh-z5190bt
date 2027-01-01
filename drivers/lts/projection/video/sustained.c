// SPDX-License-Identifier: LGPL-2.1-or-later
/* Optional VExpress-only benchmark. Link with the unmodified 8.11 ARM libc. */
typedef unsigned int u32;
typedef unsigned long long u64;
extern int read(int, void *, u32), write(int, const void *, u32), close(int);
extern int open(const char *, int, ...), dprintf(int, const char *, ...);
extern void _exit(int) __attribute__((noreturn));
#define CHECK(test) do { if (!(test)) { \
	dprintf(2, "sustained video failure at line %d: %s\n", __LINE__, #test); \
	_exit(1); \
} } while (0)

#ifdef STOCK_PARSER
/* Only the prefix of GstBuffer is needed. The firmware uses ARM GStreamer 0.10. */
struct buffer {
	u32 mini[4];
	unsigned char *data;
	u32 size;
	u64 pts, duration;
};
extern void gst_init(int *, char ***), gst_deinit(void);
extern void *gst_parse_launch(const char *, void **), *gst_bin_get_by_name(void *, const char *);
extern void *gst_caps_from_string(const char *), *gst_pad_get_negotiated_caps(void *);
extern void *gst_element_get_static_pad(void *, const char *);
extern void gst_object_unref(void *), gst_caps_unref(void *), gst_mini_object_unref(void *);
extern int gst_caps_is_subset(void *, void *), gst_element_set_state(void *, int);
extern void gst_app_src_set_caps(void *, void *);
extern struct buffer *gst_buffer_new_and_alloc(u32), *gst_app_sink_pull_buffer(void *);
extern int gst_app_src_push_buffer(void *, struct buffer *), gst_app_src_end_of_stream(void *);
extern int gst_app_sink_is_eos(void *), setenv(const char *, const char *, int);

#define CAPS "video/x-h264,stream-format=(string)byte-stream,alignment=(string)au," \
	"width=(int)840,height=(int)480,framerate=(fraction)60/1"

void _start(void)
{
	void *pipeline, *src, *sink, *caps, *actual, *pad, *error = 0;
	int file = open("/clip.h264", 0), sizes = open("/packets", 0);
	u32 frames = 0;

	CHECK(file >= 0 && sizes >= 0);
	CHECK(!setenv("GST_PLUGIN_SYSTEM_PATH", "/plugins", 1));
	CHECK(!setenv("GST_REGISTRY_FORK", "no", 1));
	CHECK(!setenv("GST_REGISTRY", "/registry", 1));
	CHECK(!setenv("HOME", "/", 1));
	CHECK(!setenv("G_DEBUG", "fatal-criticals", 1));
	gst_init(0, 0);
	pipeline = gst_parse_launch("appsrc name=src format=time ! queue ! h264parse ! "
				    CAPS " ! appsink name=sink sync=false async=false max-buffers=2", &error);
	CHECK(pipeline && !error);
	src = gst_bin_get_by_name(pipeline, "src");
	sink = gst_bin_get_by_name(pipeline, "sink");
	caps = gst_caps_from_string(CAPS);
	CHECK(src && sink && caps);
	gst_app_src_set_caps(src, caps);
	gst_caps_unref(caps);
	CHECK(gst_element_set_state(pipeline, 4));
	for (u32 i = 0; i < 120; i++) {
		struct buffer *b;
		u32 size;

		CHECK(read(sizes, &size, sizeof(size)) == sizeof(size) && size && size <= 1048576);
		b = gst_buffer_new_and_alloc(size);
		CHECK(b && b->data && b->size == size);
		CHECK(read(file, b->data, size) == (int)size);
		b->pts = (u64)i * 1000000000 / 60;
		b->duration = (u64)(i + 1) * 1000000000 / 60 - b->pts;
		CHECK(!gst_app_src_push_buffer(src, b));
	}
	CHECK(!close(file) && !close(sizes));
	CHECK(!gst_app_src_end_of_stream(src));
	for (;;) {
		struct buffer *b = gst_app_sink_pull_buffer(sink);
		if (!b)
			break;
		CHECK(b->size && b->data && b->pts == (u64)frames * 1000000000 / 60);
		for (u32 i = 0; i < b->size;) {
			int n = write(1, b->data + i, b->size - i);

			CHECK(n > 0);
			i += n;
		}
		frames++;
		gst_mini_object_unref(b);
	}
	CHECK(gst_app_sink_is_eos(sink) && frames == 120);
	pad = gst_element_get_static_pad(sink, "sink");
	CHECK(pad);
	actual = gst_pad_get_negotiated_caps(pad);
	caps = gst_caps_from_string(CAPS ",parsed=(boolean)true");
	CHECK(actual && caps && gst_caps_is_subset(actual, caps));
	gst_caps_unref(actual);
	gst_caps_unref(caps);
	gst_object_unref(pad);
	gst_object_unref(sink);
	gst_object_unref(src);
	CHECK(gst_element_set_state(pipeline, 1));
	gst_object_unref(pipeline);
	gst_deinit();
	_exit(0);
}
#else
struct time_pair { u32 sec, fraction; };
struct usage {
	struct time_pair user, system;
	u32 maxrss, rest[13];
};
extern int pipe(int *), dup2(int, int), fork(void), wait4(int, int *, int, struct usage *);
extern int execve(const char *, char *const *, char *const *);
extern int clock_gettime(int, struct time_pair *);
extern int memcmp(const void *, const void *, u32);
static char *env[] = { "LD_LIBRARY_PATH=/lib", 0 };
static char *parser[] = { "/bin/parser", 0 };
#ifdef RENDER
static char *decoder[] = { "/bin/avh-video-sink", "/dev/fb0", 0 };
#else
static char *decoder[] = { "/bin/avh-video-sink", "--check", 0 };
#endif

static u32 now_us(void)
{
	struct time_pair t;

	CHECK(!clock_gettime(1, &t));
	return t.sec * 1000000U + t.fraction / 1000;
}

static u32 cpu_us(const struct usage *usage)
{
	return (usage->user.sec + usage->system.sec) * 1000000U +
		usage->user.fraction + usage->system.fraction;
}

static void run(int parsed)
{
	struct usage sink, gst = {0};
	int input[2], output[2], dec, src = -1, status;
	char result[128], expected[128];
	int length, file = open("/expected", 0);
	u32 total = 0, begin, elapsed;

	CHECK(file >= 0);
	length = read(file, expected, sizeof(expected));
	CHECK(length > 0 && length < (int)sizeof(expected) && !close(file));
	CHECK(!pipe(output));
	if (parsed) {
		CHECK(!pipe(input));
	} else {
		input[0] = open("/clip.h264", 0);
		CHECK(input[0] >= 0);
	}
	begin = now_us();
	dec = fork();
	CHECK(dec >= 0);
	if (!dec) {
		CHECK(dup2(input[0], 0) == 0 && dup2(output[1], 2) == 2);
		close(input[0]);
		if (parsed)
			close(input[1]);
		close(output[0]);
		close(output[1]);
		execve(decoder[0], decoder, env);
		_exit(1);
	}
	CHECK(!close(input[0]) && !close(output[1]));
	if (parsed) {
		src = fork();
		CHECK(src >= 0);
		if (!src) {
			CHECK(dup2(input[1], 1) == 1);
			close(input[1]);
			close(output[0]);
			execve(parser[0], parser, env);
			_exit(1);
		}
		CHECK(!close(input[1]));
	}
	while (total < sizeof(result)) {
		int n = read(output[0], result + total, sizeof(result) - total);

		CHECK(n >= 0);
		if (!n)
			break;
		total += n;
	}
	CHECK(!close(output[0]));
	if (wait4(dec, &status, 0, &sink) != dec || status || total != (u32)length ||
	    memcmp(expected, result, total)) {
		write(2, result, total);
		_exit(1);
	}
	if (parsed)
		CHECK(wait4(src, &status, 0, &gst) == src && !status);
	elapsed = now_us() - begin;
	CHECK(sink.maxrss && cpu_us(&sink) && (!parsed || (gst.maxrss && cpu_us(&gst))));
	CHECK(write(1, result, total) == (int)total);
	dprintf(1, "AVH-VIDEO-RUN path=%s elapsed_us=%u decoder_kib=%u parser_kib=%u "
		"decoder_cpu_us=%u parser_cpu_us=%u\n", parsed ? "gst" : "direct",
		elapsed, sink.maxrss, gst.maxrss, cpu_us(&sink), cpu_us(&gst));
}

void _start(void)
{
	int fd = open("/gst-first", 0);

	if (fd >= 0)
		CHECK(!close(fd));
	run(fd >= 0);
#ifndef RENDER
	run(fd < 0);
#endif
	dprintf(1, "AVH-VIDEO-SUSTAINED-PASS\n");
	_exit(0);
}
#endif
