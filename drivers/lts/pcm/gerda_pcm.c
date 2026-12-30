// SPDX-License-Identifier: GPL-2.0-only
// AVH-Z5190BT 8.11 PCM interface for Linux 6.18, with VExpress RAM windows.
// No physical address from the receiver is mapped or accessed in the guest.
#include <linux/delay.h>
#include <linux/hrtimer.h>
#include <linux/miscdevice.h>
#include <linux/module.h>
#include <linux/of.h>
#include <linux/uio.h>
#include <linux/vmalloc.h>
#include <sound/core.h>
#include <sound/pcm.h>
#include <sound/pcm_params.h>

extern int isc_send(unsigned int dest, unsigned int channel,
		    const void *data, unsigned int len);
extern int isc_receive(unsigned int channel, void *data, unsigned int len);

static bool vm;
module_param(vm, bool, 0444);
MODULE_PARM_DESC(vm, "Use VExpress RAM and a userspace controller peer");

#define START_CAPTURE 0xffffaaaaU
#define PREPARE_STREAM 0xffffbbbbU
#define STOP_PLAYBACK 0xffffccccU
#define PAUSE_PLAYBACK 0xffffddddU
#define END_STREAM 0xffffeeeeU

/* The first two words also form a controller reply. */
struct gerda_reply {
	__le32 addr;
	__le32 len;
};

struct gerda_packet {
	struct gerda_reply data;
	__le32 reserved[2];
	u8 last;
	u8 width;
	u8 channels;
	u8 rate;
	u8 format;
	u8 route;
	__le16 slots;
	__le32 stride;
};
static_assert(sizeof(struct gerda_packet) == 28);
static_assert(offsetof(struct gerda_packet, slots) == 22);

static const unsigned int playback_rates[] = {
	8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100,
	48000, 88200, 96000, 176400, 192000,
};
static const unsigned int capture_rates[] = {
	8000, 16000, 24000, 32000, 44100, 48000,
};
static const struct snd_pcm_hw_constraint_list allowed[] = {
	{ .count = ARRAY_SIZE(playback_rates), .list = playback_rates },
	{ .count = ARRAY_SIZE(capture_rates), .list = capture_rates },
};

#define INFO (SNDRV_PCM_INFO_INTERLEAVED | SNDRV_PCM_INFO_BLOCK_TRANSFER | \
	      SNDRV_PCM_INFO_MMAP_VALID)
#define FORMATS (SNDRV_PCM_FMTBIT_S16_LE | SNDRV_PCM_FMTBIT_S24_LE)
static const struct snd_pcm_hardware gerda_hw[] = {
	[SNDRV_PCM_STREAM_PLAYBACK] = {
		.info = INFO | SNDRV_PCM_INFO_PAUSE, .formats = FORMATS,
		.rates = SNDRV_PCM_RATE_KNOT | 0x1efe,
		.rate_min = 8000, .rate_max = 192000,
		.channels_min = 1, .channels_max = 2,
		.buffer_bytes_max = SZ_1M, .period_bytes_min = 64,
		.period_bytes_max = SZ_512K, .periods_min = 3, .periods_max = 5,
	},
	[SNDRV_PCM_STREAM_CAPTURE] = {
		.info = INFO, .formats = FORMATS,
		.rates = SNDRV_PCM_RATE_KNOT | 0x8a,
		.rate_min = 8000, .rate_max = 48000,
		.channels_min = 1, .channels_max = 2,
		.buffer_bytes_max = SZ_512K, .period_bytes_min = 64,
		.period_bytes_max = SZ_256K, .periods_min = 3, .periods_max = 128,
	},
};

/* Addresses identify PCM packets only. Each guest window lives in vmalloc. */
static const u32 window_base[] = {
	0xa5a00000, 0xa5b00000, 0xa5c00000, 0xa5d00000, 0xa5d80000,
};

struct gerda {
	struct snd_card *card;
	int id;
	struct miscdevice peer;
	char peer_name[24];
	void *window;
	unsigned int size;
	atomic_t open;
	struct snd_pcm_substream *sub;
	struct hrtimer timer;
	struct work_struct poll;
	ktime_t interval;
	atomic_t running;
	/* ALSA ring, controller producer, and completed transfer cursors differ. */
	spinlock_t cursor_lock;
	unsigned int pos, peer_pos, slot, partial, stride, limit;
	bool transfer_failed;
	/* Absolute playback byte counts, independent of both ring sizes. */
	u64 written, sent, acked, played, clock_base;
	ktime_t started;
	bool ended;
	unsigned int prefetched;
	u8 rate;
};
static struct gerda cards[ARRAY_SIZE(window_base)];
static struct device *parent;

static int gerda_send(struct gerda *g, u32 addr, u32 len)
{
	struct snd_pcm_runtime *rt = g->sub->runtime;
	bool capture = g->sub->stream == SNDRV_PCM_STREAM_CAPTURE;
	u32 stride = g->stride;
	struct gerda_packet packet = {
		.data = { cpu_to_le32(addr), cpu_to_le32(len) },
		.last = addr == END_STREAM,
		.width = 12, .channels = rt->channels, .rate = g->rate,
		.format = rt->format == SNDRV_PCM_FORMAT_S16_LE ? 1 : 2,
	};
	int ret;

	/* Capture prepare negotiates 10 ms slots, then START uses ALSA periods. */
	if (capture && addr == PREPARE_STREAM)
		stride = ALIGN(rt->rate * rt->frame_bits / 800, 64);
	packet.slots = cpu_to_le16(g->size / stride);
	if (!capture && addr == PREPARE_STREAM) {
		u8 dev = g->sub->pcm->device;

		packet.route = !g->id && dev == 3 ? 2 : dev;
	}
	if (capture && addr != PREPARE_STREAM)
		packet.stride = cpu_to_le32(stride);
	ret = isc_send(0, 2 + g->id * 2, &packet, sizeof(packet));
	return ret == sizeof(packet) ? 0 : (ret == -4 ? -ENOSPC : -EIO);
}

static int receive(struct gerda *g, struct gerda_reply *reply)
{
	int ret = isc_receive(3 + g->id * 2, reply, sizeof(*reply));

	if (ret == -5)
		return -EAGAIN;
	return ret == sizeof(*reply) ? 0 : -EIO;
}

/* Stock playback schedules from .pointer on timer notifications. Capture
 * advances only when the peer has actually filled the next block. */
static void gerda_poll(struct work_struct *work)
{
	struct gerda *g = container_of(work, struct gerda, poll);
	struct snd_pcm_substream *sub = g->sub;
	struct gerda_reply reply;
	u32 addr, len, offset, old, size = snd_pcm_lib_buffer_bytes(sub);
	u32 period = snd_pcm_lib_period_bytes(sub);

	if (!atomic_read(&g->running))
		return;
	if (sub->stream == SNDRV_PCM_STREAM_PLAYBACK) {
		snd_pcm_period_elapsed(sub);
		return;
	}
	if (receive(g, &reply))
		return;

	addr = le32_to_cpu(reply.addr);
	len = le32_to_cpu(reply.len);
	if (addr >= START_CAPTURE)
		return; /* command acknowledgment */
	offset = addr - window_base[g->id];
	if (!len || offset != g->peer_pos || offset >= g->limit ||
	    len > g->limit - offset || len >= size || !frame_aligned(sub->runtime, len)) {
		snd_pcm_stop_xrun(sub);
		return;
	}
	spin_lock_irq(&g->cursor_lock);
	g->peer_pos = (offset + len) % g->limit;
	old = READ_ONCE(g->pos);
	WRITE_ONCE(g->pos, (old + len) % size);
	spin_unlock_irq(&g->cursor_lock);
	/* ALSA expects one notification even if multiple periods elapsed. */
	if (old % period + len >= period)
		snd_pcm_period_elapsed(sub);
}

static enum hrtimer_restart gerda_tick(struct hrtimer *timer)
{
	struct gerda *g = container_of(timer, struct gerda, timer);

	if (!atomic_read(&g->running))
		return HRTIMER_NORESTART;
	schedule_work(&g->poll);
	hrtimer_forward_now(timer, g->interval);
	return HRTIMER_RESTART;
}

static int gerda_open(struct snd_pcm_substream *sub)
{
	struct gerda *g = snd_pcm_substream_chip(sub);
	struct snd_pcm_runtime *rt = sub->runtime;
	int ret;

	if (atomic_cmpxchg(&g->open, 0, 1))
		return -EBUSY;
	rt->hw = gerda_hw[sub->stream];
	ret = snd_pcm_hw_constraint_list(rt, 0, SNDRV_PCM_HW_PARAM_RATE,
					 &allowed[sub->stream]);
	if (ret < 0) {
		atomic_set(&g->open, 0);
		return ret;
	}
	g->sub = sub;
	return 0;
}

static int gerda_sync_stop(struct snd_pcm_substream *sub)
{
	struct gerda *g = snd_pcm_substream_chip(sub);

	atomic_set(&g->running, 0);
	hrtimer_cancel(&g->timer);
	cancel_work_sync(&g->poll);
	return 0;
}

static int gerda_close(struct snd_pcm_substream *sub)
{
	struct gerda *g = snd_pcm_substream_chip(sub);

	gerda_sync_stop(sub);
	g->sub = NULL;
	atomic_set(&g->open, 0);
	return 0;
}

static int gerda_hw_params(struct snd_pcm_substream *sub, struct snd_pcm_hw_params *p)
{
	sub->runtime->dma_bytes = params_buffer_bytes(p);
	return 0;
}

static int gerda_prepare(struct snd_pcm_substream *sub)
{
	struct gerda *g = snd_pcm_substream_chip(sub);
	struct snd_pcm_runtime *rt = sub->runtime;
	struct gerda_reply reply;
	unsigned long end;
	u32 period = snd_pcm_lib_period_bytes(sub);
	int i, ret;

	gerda_sync_stop(sub);
	for (i = 0; i < ARRAY_SIZE(playback_rates); i++)
		if (rt->rate == playback_rates[i])
			break;
	if (i == ARRAY_SIZE(playback_rates) || snd_pcm_lib_buffer_bytes(sub) > g->size)
		return -EINVAL;
	g->rate = ARRAY_SIZE(playback_rates) - 1 - i;
	g->stride = sub->stream == SNDRV_PCM_STREAM_CAPTURE ?
		ALIGN(period, 64) : round_down(period, 64);
	if (!g->stride)
		return -EINVAL;
	g->limit = g->size - g->size % g->stride;
	g->pos = g->peer_pos = g->slot = g->partial = 0;
	g->transfer_failed = false;
	g->written = g->sent = g->acked = g->played = 0;
	g->prefetched = 0;
	g->ended = false;
	g->interval = ns_to_ktime(DIV_ROUND_UP_ULL((u64)rt->period_size * NSEC_PER_SEC,
						 rt->rate));
	if (sub->stream == SNDRV_PCM_STREAM_PLAYBACK && sub->pcm->device == 4)
		g->interval = ms_to_ktime(5);
	ret = gerda_send(g, PREPARE_STREAM, 0);
	if (ret)
		return ret;
	/* A stalled peer must not leave a task spinning in prepare forever. */
	end = jiffies + msecs_to_jiffies(250);
	do {
		ret = receive(g, &reply);
		if (!ret && le32_to_cpu(reply.addr) == PREPARE_STREAM)
			return 0;
		if (ret && ret != -EAGAIN)
			return ret;
		usleep_range(500, 1000);
	} while (time_before(jiffies, end));
	return -ETIMEDOUT;
}

static int gerda_trigger(struct snd_pcm_substream *sub, int cmd)
{
	struct gerda *g = snd_pcm_substream_chip(sub);
	bool capture = sub->stream == SNDRV_PCM_STREAM_CAPTURE;
	int ret;

	switch (cmd) {
	case SNDRV_PCM_TRIGGER_START:
	case SNDRV_PCM_TRIGGER_RESUME:
	case SNDRV_PCM_TRIGGER_PAUSE_RELEASE:
		if (capture) {
			ret = gerda_send(g, START_CAPTURE, 0);
			if (ret)
				return ret;
		} else {
			g->clock_base = g->played;
			g->started = ktime_get();
		}
		atomic_set(&g->running, 1);
		hrtimer_start(&g->timer, g->interval, HRTIMER_MODE_REL_SOFT);
		return 0;
	case SNDRV_PCM_TRIGGER_PAUSE_PUSH:
		ret = gerda_send(g, PAUSE_PLAYBACK, 0);
		if (!ret)
			atomic_set(&g->running, 0);
		return ret;
	case SNDRV_PCM_TRIGGER_SUSPEND:
		atomic_set(&g->running, 0);
		return capture ? gerda_send(g, END_STREAM, 0) : 0;
	case SNDRV_PCM_TRIGGER_STOP:
		atomic_set(&g->running, 0);
		if (!capture && g->ended)
			return 0;
		return gerda_send(g, capture ? END_STREAM : STOP_PLAYBACK, 0);
	default:
		return -EINVAL;
	}
}

static u32 ring_pos(u64 total, u32 limit)
{
	u32 pos;

	div_u64_rem(total, limit, &pos);
	return pos;
}

/* cursor_lock protects publishing new audio and scheduling it from .pointer.
 * All ISC traffic here uses nonblocking base channels. */
static int submit_playback(struct gerda *g, u64 target, unsigned int budget)
{
	while (g->sent + g->stride <= target && budget--) {
		int ret = gerda_send(g, window_base[g->id] + g->slot, g->stride);

		if (ret) {
			g->transfer_failed = true;
			return ret;
		}
		g->sent += g->stride;
		g->slot = (g->slot + g->stride) % g->limit;
	}
	return 0;
}

static int playback_replies(struct gerda *g)
{
	struct gerda_reply reply;
	unsigned int i;

	for (i = 0; i < 128; i++) {
		u32 address, len;
		int ret = receive(g, &reply);

		if (ret == -EAGAIN)
			break;
		if (ret)
			return ret;
		address = le32_to_cpu(reply.addr);
		len = le32_to_cpu(reply.len);
		if (address >= START_CAPTURE)
			continue;
		if (address != window_base[g->id] + g->peer_pos || !len ||
		    len > g->limit - g->peer_pos || len > g->sent - g->acked ||
		    !frame_aligned(g->sub->runtime, len))
			return -EIO;
		g->acked += len;
		g->peer_pos = (g->peer_pos + len) % g->limit;
	}
	return 0;
}

static snd_pcm_uframes_t playback_pointer(struct gerda *g)
{
	struct snd_pcm_runtime *rt = g->sub->runtime;
	bool special = g->sub->pcm->device == 4;
	bool draining = rt->state == SNDRV_PCM_STATE_DRAINING;
	u64 target, frames;

	guard(spinlock_irqsave)(&g->cursor_lock);
	if (g->transfer_failed)
		return SNDRV_PCM_POS_XRUN;
	if (!atomic_read(&g->running) || g->ended)
		return g->pos;
	if (special) {
		/* Device 4 follows the controller's 4-byte position counter. */
		if (submit_playback(g, g->written, UINT_MAX) || playback_replies(g))
			return SNDRV_PCM_POS_XRUN;
		g->played = g->acked;
		frames = g->acked >> 2;
	} else {
		u64 us = ktime_us_delta(ktime_get(), g->started);

		frames = DIV_ROUND_UP_ULL(us * rt->rate, USEC_PER_SEC);
		target = g->clock_base + frames * (rt->frame_bits / 8);
		if (target >= g->written && !draining)
			return SNDRV_PCM_POS_XRUN;
		g->played = min(target, g->written);
		if (submit_playback(g, g->played, UINT_MAX) || playback_replies(g))
			return SNDRV_PCM_POS_XRUN;
		if (draining && target >= g->written) {
			u32 tail = g->written - g->sent;

			if (tail) {
				memset(g->window + g->slot + tail, 0, g->stride - tail);
				if (submit_playback(g, g->sent + g->stride, 1))
					return SNDRV_PCM_POS_XRUN;
			}
			if (gerda_send(g, END_STREAM, 0))
				return SNDRV_PCM_POS_XRUN;
			g->ended = true;
		}
		frames = div_u64(g->played, rt->frame_bits / 8);
	}
	g->pos = ring_pos(frames, rt->buffer_size);
	return g->pos;
}

static snd_pcm_uframes_t gerda_pointer(struct snd_pcm_substream *sub)
{
	struct gerda *g = snd_pcm_substream_chip(sub);

	if (sub->stream == SNDRV_PCM_STREAM_PLAYBACK)
		return playback_pointer(g);
	return bytes_to_frames(sub->runtime, READ_ONCE(g->pos));
}

static int playback_copy(struct gerda *g, struct iov_iter *iter, unsigned long bytes)
{
	u32 cursor, first;
	u64 before;

	scoped_guard(spinlock_irqsave, &g->cursor_lock) {
		if (g->transfer_failed || g->ended)
			return -EPIPE;
		before = g->written;
		if (before + bytes - g->acked > g->limit)
			return -EAGAIN;
		cursor = ring_pos(before, g->limit);
	}
	first = min_t(unsigned long, bytes, g->limit - cursor);
	if (copy_from_iter(g->window + cursor, first, iter) != first ||
	    copy_from_iter(g->window, bytes - first, iter) != bytes - first)
		return -EFAULT;
	guard(spinlock_irqsave)(&g->cursor_lock);
	if (g->written != before || g->ended || g->transfer_failed)
		return -EPIPE;
	g->written += bytes;
	if (g->sub->pcm->device == 4 && g->prefetched < 2) {
		u64 prev = g->sent;
		int ret = submit_playback(g, g->written, 2 - g->prefetched);

		g->prefetched += div_u64(g->sent - prev, g->stride);
		return ret;
	}
	return 0;
}

static int gerda_copy(struct snd_pcm_substream *sub, int channel,
		      unsigned long pos, struct iov_iter *iter, unsigned long bytes)
{
	struct gerda *g = snd_pcm_substream_chip(sub);
	u32 cursor, first, available;
	int ret;

	if (bytes > g->limit)
		return -EINVAL;
	if (sub->stream == SNDRV_PCM_STREAM_PLAYBACK)
		return playback_copy(g, iter, bytes);
	if (g->transfer_failed)
		return -EPIPE;
	/* Gerda advances through its whole reserved window independently of
	 * the much smaller ALSA ring. A short read does not release a slot.
	 */
	cursor = g->slot + g->partial;
	first = min_t(unsigned long, bytes, g->limit - cursor);
	if (copy_to_iter(g->window + cursor, first, iter) != first ||
	    copy_to_iter(g->window, bytes - first, iter) != bytes - first) {
		return -EFAULT;
	}
	available = g->partial + bytes;
	while (available >= g->stride) {
		ret = gerda_send(g, window_base[g->id] + g->slot, g->stride);
		if (ret) {
			/* A partial batch cannot be retried without duplicating a slot. */
			g->transfer_failed = true;
			return ret;
		}
		g->slot = (g->slot + g->stride) % g->limit;
		available -= g->stride;
	}
	g->partial = available;
	return 0;
}

static int gerda_fill_silence(struct snd_pcm_substream *sub, int channel,
			      unsigned long pos, unsigned long bytes)
{
	struct gerda *g = snd_pcm_substream_chip(sub);
	unsigned long flags;
	u32 size = snd_pcm_lib_buffer_bytes(sub);
	u32 offset, first;

	if (!g->limit || pos >= size || bytes > size - pos)
		return -EINVAL;
	/* Translate the ALSA silence range into the larger controller ring. */
	spin_lock_irqsave(&g->cursor_lock, flags);
	offset = (ring_pos(g->played, g->limit) +
		  (pos + size - frames_to_bytes(sub->runtime, g->pos)) % size) % g->limit;
	spin_unlock_irqrestore(&g->cursor_lock, flags);
	first = min_t(unsigned long, bytes, g->limit - offset);
	memset(g->window + offset, 0, first);
	memset(g->window, 0, bytes - first);
	return 0;
}

static const struct snd_pcm_ops ops = {
	.open = gerda_open,
	.close = gerda_close,
	.ioctl = snd_pcm_lib_ioctl,
	.hw_params = gerda_hw_params,
	.prepare = gerda_prepare,
	.trigger = gerda_trigger,
	.sync_stop = gerda_sync_stop,
	.pointer = gerda_pointer,
	.copy = gerda_copy,
	.fill_silence = gerda_fill_silence,
};

/* QEMU controller peer. Root-only, limited to allocated RAM. */
static ssize_t peer_read(struct file *file, char __user *buf, size_t n, loff_t *pos)
{
	struct gerda *g = container_of(file->private_data, struct gerda, peer);

	if (g->id >= 3)
		return -EINVAL;
	return simple_read_from_buffer(buf, n, pos, g->window, g->size);
}

static ssize_t peer_write(struct file *file, const char __user *buf, size_t n,
			  loff_t *pos)
{
	struct gerda *g = container_of(file->private_data, struct gerda, peer);

	if (g->id < 3)
		return -EINVAL;
	return simple_write_to_buffer(g->window, g->size, pos, buf, n);
}

static const struct file_operations peer_ops = {
	.owner = THIS_MODULE,
	.read = peer_read,
	.write = peer_write,
	.llseek = default_llseek,
};

static int create_card(struct gerda *g, int id)
{
	bool capture = id >= 3;
	unsigned int dev;
	char name[16];
	int ret;

	g->id = id;
	spin_lock_init(&g->cursor_lock);
	g->size = capture ? SZ_512K : SZ_1M;
	g->window = vzalloc(g->size);
	if (!g->window)
		return -ENOMEM;
	hrtimer_setup(&g->timer, gerda_tick, CLOCK_MONOTONIC, HRTIMER_MODE_REL_SOFT);
	INIT_WORK(&g->poll, gerda_poll);
	snprintf(name, sizeof(name), "gerda%d", id);
	ret = snd_card_new(parent, -1, name, THIS_MODULE, 0, &g->card);
	if (ret)
		return ret;
	strscpy(g->card->driver, "Gerda PCM");
	strscpy(g->card->shortname, "Panasonic gerda-pcm");
	strscpy(g->card->longname, "Panasonic gerda-pcm Sound Card");
	for (dev = 0; dev < (id < 2 ? 5 : 4); dev++) {
		struct snd_pcm *pcm;

		ret = snd_pcm_new(g->card, "gerda-pcm", dev, !capture, capture, &pcm);
		if (ret)
			return ret;
		pcm->private_data = g;
		strscpy(pcm->name, "gerda-pcm pcm");
		snd_pcm_set_ops(pcm, capture ? SNDRV_PCM_STREAM_CAPTURE :
				SNDRV_PCM_STREAM_PLAYBACK, &ops);
	}
	snprintf(g->peer_name, sizeof(g->peer_name), "gerda-peer%d", id);
	g->peer.name = g->peer_name;
	g->peer.fops = &peer_ops;
	g->peer.minor = MISC_DYNAMIC_MINOR;
	g->peer.mode = 0600;
	ret = misc_register(&g->peer);
	if (ret)
		return ret;
	return snd_card_register(g->card);
}

static void gerda_exit(void)
{
	int i;

	for (i = ARRAY_SIZE(cards) - 1; i >= 0; --i) {
		struct gerda *g = &cards[i];

		if (!IS_ERR_OR_NULL(g->peer.this_device))
			misc_deregister(&g->peer);
		if (g->card)
			snd_card_free(g->card);
		vfree(g->window);
	}
	root_device_unregister(parent);
}

static int __init gerda_init(void)
{
	int i, ret;

	if (!vm || !of_machine_is_compatible("arm,vexpress,v2p-ca9"))
		return -ENODEV;
	parent = root_device_register("gerda-pcm");
	if (IS_ERR(parent))
		return PTR_ERR(parent);
	for (i = 0; i < ARRAY_SIZE(cards); i++) {
		ret = create_card(&cards[i], i);
		if (ret) {
			gerda_exit();
			return ret;
		}
	}
	return 0;
}

module_init(gerda_init);
module_exit(gerda_exit);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("Gerda ALSA PCM and ISC transport (VExpress only)");
