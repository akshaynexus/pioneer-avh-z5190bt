// SPDX-License-Identifier: LGPL-2.1-or-later
// A raw Annex B stream enters on stdin. No device is opened in --check mode.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <linux/fb.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/un.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>

#include <libavcodec/avcodec.h>
#include <libavutil/adler32.h>
#include <libavutil/error.h>
#include "../vexpress.h"

enum {
	WIDTH = 840, HEIGHT = 480,
	READ_BYTES = 16384, MAX_ACCESS_UNIT = 8 * 1024 * 1024,
	MAX_PIXELS = 2048 * 1152
};

_Static_assert(sizeof(struct fb_var_screeninfo) == 160, "ARM fbdev variable info ABI");
_Static_assert(sizeof(struct fb_fix_screeninfo) == 68, "ARM fbdev fixed info ABI");

struct sink {
	uint8_t *pixels;
	unsigned int pitch, red_shift, blue_shift;
	int width, height, material;
	uint64_t frames;
	AVAdler checksum;
};

static int has_prefix(const char *path, const char *prefix, size_t length)
{
	char buf[64];
	int fd = open(path, O_RDONLY | O_CLOEXEC);
	if (fd < 0)
		return 0;
	ssize_t n = read(fd, buf, sizeof(buf));
	close(fd);
	return n >= (ssize_t)length && !memcmp(buf, prefix, length);
}

static int open_vfb(struct sink *s)
{
	static const char name[] = "Virtual FB\n";
	struct fb_fix_screeninfo fix;
	struct fb_var_screeninfo var;
	int ret = AVERROR(ENODEV);

	// Check both identities before opening any framebuffer for writing.
	if (!avh_is_test_board() ||
	    !has_prefix("/sys/class/graphics/fb0/name", name, sizeof(name) - 1))
		return ret;
	int fd = open("/dev/fb0", O_RDWR | O_CLOEXEC | O_NOFOLLOW);
	if (fd < 0)
		return AVERROR(errno);
	if (ioctl(fd, FBIOGET_FSCREENINFO, &fix) ||
	    ioctl(fd, FBIOGET_VSCREENINFO, &var))
		goto io_error;
	if (strncmp(fix.id, "Virtual FB", sizeof(fix.id)))
		goto done;

	// vfb can select a fallback mode when 840x480 is absent from modedb.
	if (var.xres != WIDTH || var.yres != HEIGHT || var.bits_per_pixel != 16 ||
	    var.xoffset || var.yoffset || var.transp.length) {
		var.xres = var.xres_virtual = WIDTH;
		var.yres = var.yres_virtual = HEIGHT;
		var.xoffset = var.yoffset = var.transp.length = 0;
		var.bits_per_pixel = 16;
		var.activate = FB_ACTIVATE_NOW;
		if (ioctl(fd, FBIOPUT_VSCREENINFO, &var) ||
		    ioctl(fd, FBIOGET_VSCREENINFO, &var) ||
		    ioctl(fd, FBIOGET_FSCREENINFO, &fix))
			goto io_error;
	}
	if (var.xres != WIDTH || var.yres != HEIGHT || var.bits_per_pixel != 16 ||
	    var.xoffset || var.yoffset || var.transp.length || var.grayscale ||
	    fix.type != FB_TYPE_PACKED_PIXELS || fix.visual != FB_VISUAL_TRUECOLOR ||
	    fix.line_length < WIDTH * 2 || fix.line_length % 2 ||
	    fix.line_length > fix.smem_len / HEIGHT ||
	    var.red.length != 5 || var.green.length != 6 || var.blue.length != 5 ||
	    var.red.msb_right || var.green.msb_right || var.blue.msb_right ||
	    var.green.offset != 5 || !((var.red.offset == 0 && var.blue.offset == 11) ||
	                              (var.red.offset == 11 && var.blue.offset == 0)))
		goto done;
	s->pitch = fix.line_length;
	s->red_shift = var.red.offset;
	s->blue_shift = var.blue.offset;
	s->pixels = mmap(NULL, s->pitch * HEIGHT, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if (s->pixels == MAP_FAILED) {
		s->pixels = NULL;
		goto io_error;
	}
	ret = 0;
	goto done;
io_error:
	ret = AVERROR(errno);
done:
	close(fd);
	return ret;
}

// The panel retains the active screen and sends only a fixed-size staging
// file. A lease ends as soon as the panel drops this private socket.
static int open_material(struct sink *s)
{
	const char *ticket = getenv("AVH_MATERIAL_VIDEO");
	const char hex[] = "0123456789abcdef";
	uint8_t hello[20] = {1, 'a', 2, 0};
	if (!ticket || strlen(ticket) != 32)
		return AVERROR(EACCES);
	for (size_t i = 0; i < 16; i++) {
		const char *hi = strchr(hex, ticket[2 * i]);
		const char *lo = strchr(hex, ticket[2 * i + 1]);
		if (!hi || !lo)
			return AVERROR(EACCES);
		hello[i + 4] = (uint8_t)((hi - hex) * 16 + (lo - hex));
	}
	unsetenv("AVH_MATERIAL_VIDEO");
	struct sockaddr_un addr = {
		.sun_family = AF_UNIX, .sun_path = "/var/run/avh-material/panel.sock"
	};
	int sock = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
	if (sock < 0)
		return AVERROR(errno);
	s->material = sock;
	struct timeval limit = { .tv_sec = 2 };
	struct ucred peer;
	socklen_t size = sizeof(peer);
	if (setsockopt(sock, SOL_SOCKET, SO_SNDTIMEO, &limit, sizeof(limit)) ||
	    setsockopt(sock, SOL_SOCKET, SO_RCVTIMEO, &limit, sizeof(limit)) ||
	    connect(sock, (struct sockaddr *)&addr, sizeof(addr)) ||
	    getsockopt(sock, SOL_SOCKET, SO_PEERCRED, &peer, &size))
		return AVERROR(errno);
	if (size != sizeof(peer) || peer.uid != geteuid())
		return AVERROR(EACCES);
	if (send(sock, hello, sizeof(hello), MSG_NOSIGNAL) != (ssize_t)sizeof(hello))
		return AVERROR(EIO);
	uint8_t tag;
	struct iovec iov = { &tag, 1 };
	union { struct cmsghdr align; char bytes[CMSG_SPACE(sizeof(int))]; } ctrl;
	struct msghdr msg = {
		.msg_iov = &iov, .msg_iovlen = 1,
		.msg_control = ctrl.bytes, .msg_controllen = sizeof(ctrl.bytes)
	};
	if (recvmsg(sock, &msg, MSG_CMSG_CLOEXEC) != 1 ||
	    (msg.msg_flags & (MSG_CTRUNC | MSG_TRUNC)))
		return AVERROR(EPROTO);
	struct cmsghdr *c = CMSG_FIRSTHDR(&msg);
	if (!c || c->cmsg_level != SOL_SOCKET || c->cmsg_type != SCM_RIGHTS ||
	    c->cmsg_len != CMSG_LEN(sizeof(int)) || msg.msg_controllen != sizeof(ctrl.bytes))
		return AVERROR(EPROTO);
	int fd;
	memcpy(&fd, CMSG_DATA(c), sizeof(fd));
	struct stat st;
	int ret = AVERROR(EINVAL);
	const int seals = F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_SEAL;
	if ((tag != 1 && tag != 2) || fstat(fd, &st) || !S_ISREG(st.st_mode) ||
	    st.st_size != WIDTH * HEIGHT * 2 || fcntl(fd, F_GET_SEALS) != seals)
		goto done;
	s->red_shift = tag == 1 ? 11 : 0;
	s->blue_shift = 11 - s->red_shift;
	s->pitch = WIDTH * 2;
	s->pixels = mmap(NULL, s->pitch * HEIGHT, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if (s->pixels == MAP_FAILED) {
		ret = AVERROR(errno);
		s->pixels = NULL;
	} else {
		ret = 0;
	}
done:
	close(fd);
	return ret;
}

static unsigned int clip(int value)
{
	value = (value + 128) >> 8;
	return value < 0 ? 0 : value > 255 ? 255 : value;
}

// Scale square-pixel projection video to fit, leaving black bars. Linux vfb
// puts red in the low five bits. Read the channel offsets from fbdev.
static void draw(const struct sink *s, const AVFrame *f)
{
	const int hd = f->colorspace == AVCOL_SPC_BT709;
	const int full = f->color_range == AVCOL_RANGE_JPEG || f->format == AV_PIX_FMT_YUVJ420P;
	const int rv = full ? (hd ? 403 : 359) : (hd ? 459 : 409);
	const int gu = full ? (hd ? 48 : 88) : (hd ? 55 : 100);
	const int gv = full ? (hd ? 120 : 183) : (hd ? 136 : 208);
	const int bu = full ? (hd ? 475 : 454) : (hd ? 541 : 516);
	int w = WIDTH, h = HEIGHT;
	int columns[WIDTH];

	if (f->width * h > f->height * w)
		h = FFMAX(1, f->height * w / f->width);
	else
		w = FFMAX(1, f->width * h / f->height);
	if (s->width != f->width || s->height != f->height)
		memset(s->pixels, 0, s->pitch * HEIGHT);
	for (int x = 0; x < w; x++)
		columns[x] = x * f->width / w;
	for (int y = 0; y < h; y++) {
		int row = y * f->height / h;
		const uint8_t *yp = f->data[0] + row * f->linesize[0];
		const uint8_t *up = f->data[1] + (row / 2) * f->linesize[1];
		const uint8_t *vp = f->data[2] + (row / 2) * f->linesize[2];
		uint16_t *dst = (uint16_t *)(s->pixels + (y + (HEIGHT - h) / 2) * s->pitch);
		dst += (WIDTH - w) / 2;
		for (int x = 0; x < w; x++) {
			int col = columns[x];
			int luma = full ? 256 * yp[col] : 298 * (yp[col] - 16);
			int u = up[col / 2] - 128, v = vp[col / 2] - 128;
			unsigned int r = clip(luma + rv * v);
			unsigned int g = clip(luma - gu * u - gv * v);
			unsigned int b = clip(luma + bu * u);
			dst[x] = ((r >> 3) << s->red_shift) | ((g >> 2) << 5) |
			         ((b >> 3) << s->blue_shift);
		}
	}
}

static int output(struct sink *s, const AVFrame *f)
{
	if ((f->flags & AV_FRAME_FLAG_CORRUPT) || f->decode_error_flags ||
	    f->width <= 0 || f->height <= 0 || f->width > 2048 || f->height > 2048)
		return AVERROR_INVALIDDATA;
	if (f->format != AV_PIX_FMT_YUV420P && f->format != AV_PIX_FMT_YUVJ420P)
		return AVERROR(ENOTSUP);

	// Hash only visible samples, in display order, never the decoder padding.
	for (int plane = 0; plane < 3; plane++) {
		int width = plane ? (f->width + 1) / 2 : f->width;
		int height = plane ? (f->height + 1) / 2 : f->height;
		for (int row = 0; row < height; row++)
			s->checksum = av_adler32_update(s->checksum,
				f->data[plane] + row * f->linesize[plane], width);
	}
	if (s->pixels) {
		draw(s, f);
		if (s->material >= 0) {
			uint8_t ack, ready = 1;
			if (send(s->material, &ready, 1, MSG_NOSIGNAL) != 1 ||
			    recv(s->material, &ack, 1, 0) != 1 || ack != 1)
				return AVERROR(EPIPE);
			if (!s->frames)
				fprintf(stderr, "AVH-MATERIAL-FRAME-PASS\n");
		}
		// One whole record on the parent's private status socket, only
		// after a decoded frame has actually been drawn on the panel.
		if (!s->frames) {
			static const char first[] = "AVH-PROJECTION-FRAME\n";
			if (write(STDOUT_FILENO, first, sizeof(first) - 1) < 0)
				return AVERROR(errno);
		}
	}
	s->width = f->width;
	s->height = f->height;
	s->frames++;
	return 0;
}

static int decode(struct sink *s, AVCodecContext *ctx, AVFrame *frame, const AVPacket *pkt)
{
	int ret = avcodec_send_packet(ctx, pkt);
	if (ret < 0)
		return ret;
	while ((ret = avcodec_receive_frame(ctx, frame)) == 0) {
		ret = output(s, frame);
		av_frame_unref(frame);
		if (ret < 0)
			return ret;
	}
	if (ret == (pkt ? AVERROR(EAGAIN) : AVERROR_EOF))
		return 0;
	return ret;
}

static int stream(struct sink *s, AVCodecContext *ctx, AVCodecParserContext *parser,
                  AVPacket *pkt, AVFrame *frame)
{
	uint8_t buffer[READ_BYTES + AV_INPUT_BUFFER_PADDING_SIZE];
	size_t pending = 0;

	for (;;) {
		ssize_t count = read(STDIN_FILENO, buffer, READ_BYTES);
		if (count < 0) {
			if (errno == EINTR)
				continue;
			return AVERROR(errno);
		}
		memset(buffer + count, 0, AV_INPUT_BUFFER_PADDING_SIZE);
		int left = count;
		// A zero-byte parse flushes the last Annex B access unit at EOF.
		do {
			int used = av_parser_parse2(parser, ctx, &pkt->data, &pkt->size,
				buffer + count - left, left, AV_NOPTS_VALUE, AV_NOPTS_VALUE, -1);
			if (used < 0 || used > left || (left && !used && !pkt->size))
				return AVERROR_INVALIDDATA;
			pending += used;
			if (pending > MAX_ACCESS_UNIT || pkt->size > MAX_ACCESS_UNIT)
				return AVERROR(EFBIG);
			left -= used;
			if (pkt->size) {
				int ret = decode(s, ctx, frame, pkt);
				if (ret < 0)
					return ret;
				pending = 0;
			}
		} while (left);
		if (!count)
			break;
	}
	// Delayed B pictures still belong to the stream.
	int ret = decode(s, ctx, frame, NULL);
	if (ret == 0 && !s->frames)
		return AVERROR_INVALIDDATA;
	return ret;
}

int main(int argc, char **argv)
{
	struct sink sink = { .checksum = 1, .material = -1 };
	int ret = AVERROR(ENOMEM);

	if (argc != 2 || (strcmp(argv[1], "--check") && strcmp(argv[1], "--material") &&
	                  strcmp(argv[1], "/dev/fb0"))) {
		fprintf(stderr, "Usage: avh-video-sink --check|--material|/dev/fb0 <stream.h264\n");
		return 2;
	}
	av_log_set_level(AV_LOG_ERROR);
	const AVCodec *codec = avcodec_find_decoder(AV_CODEC_ID_H264);
	AVCodecContext *ctx = avcodec_alloc_context3(codec);
	AVCodecParserContext *parser = av_parser_init(AV_CODEC_ID_H264);
	AVPacket *pkt = av_packet_alloc();
	AVFrame *frame = av_frame_alloc();
	if (!codec || !ctx || !parser || !pkt || !frame)
		goto done;
	ctx->thread_count = 1;
	ctx->max_pixels = MAX_PIXELS;
	ctx->err_recognition = AV_EF_EXPLODE | AV_EF_CAREFUL;
	ret = avcodec_open2(ctx, codec, NULL);
	if (ret >= 0 && !strcmp(argv[1], "/dev/fb0"))
		ret = open_vfb(&sink);
	if (ret >= 0 && !strcmp(argv[1], "--material"))
		ret = open_material(&sink);
	if (ret >= 0)
		ret = stream(&sink, ctx, parser, pkt, frame);
done:
	if (sink.material >= 0)
		close(sink.material);
	if (sink.pixels)
		munmap(sink.pixels, sink.pitch * HEIGHT);
	av_frame_free(&frame);
	av_packet_free(&pkt);
	if (parser)
		av_parser_close(parser);
	avcodec_free_context(&ctx);
	if (ret < 0) {
		fprintf(stderr, "avh-video-sink: %s\n", av_err2str(ret));
		return 1;
	}
	fprintf(stderr, "AVH-VIDEO width=%d height=%d frames=%" PRIu64 " adler32=%08" PRIx32 "\n",
	        sink.width, sink.height, sink.frames, sink.checksum);
	return 0;
}
