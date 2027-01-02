// SPDX-License-Identifier: GPL-2.0-only
// AVH-Z5190BT 8.11 PCM interface for Linux 6.18. Only a board-owned
// reserved region can back hardware streams. VM peers use private RAM.
#include <linux/delay.h>
#include <linux/hrtimer.h>
#include <linux/io.h>
#include <linux/miscdevice.h>
#include <linux/module.h>
#include <linux/of.h>
#include <linux/uio.h>
#include <linux/vmalloc.h>
#include <linux/workqueue.h>
#include <sound/core.h>
#include <sound/pcm.h>
#include <sound/pcm_params.h>
#include "gerda-memory.h"

extern bool isc_is_loopback(void);
extern int isc_send(unsigned int dest, unsigned int channel,
		    const void *data, unsigned int len);
extern int isc_receive(unsigned int channel, void *data, unsigned int len);

static bool vm;
module_param(vm, bool, 0444);
MODULE_PARM_DESC(vm, "Isolated VExpress RAM with a test controller peer");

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
		.info = INFO | SNDRV_PCM_INFO_PAUSE | SNDRV_PCM_INFO_DRAIN_TRIGGER,
		.formats = FORMATS,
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

/* Exact 4 MiB shared Audio DMA ring pool (0xa5a00000..0xa5e00000), proven
 * identically in Part 0 ROM (0x20670a40..0x20670a77) and stock gerda_pcm.ko
 * (.data+0x364). CPU 0 programs these physical addresses into Audio DMA
 * (0x9c045a20/0x9c045c20) and accesses them uncached (VA 0xadd00000 alias),
 * matching stock gerda_pcm.ko's MT_DEVICE ioremap and devm_ioremap_resource()
 * below. The Gerda VM fixture uses a translated guest address; plain VExpress
 * retains private test buffers.
 */
#define VM_WINDOW_BASE 0x6a000000
#define PCM_POOL_SIZE SZ_4M
static const u32 window_base[] = {
	0xa5a00000, 0xa5b00000, 0xa5c00000, 0xa5d00000, 0xa5d80000,
};

struct gerda {
	struct snd_card *card;
	int id;
	struct miscdevice peer;
	char peer_name[24];
	void *window;
	void __iomem *io;
	unsigned int size;
	atomic_t open;
	struct snd_pcm_substream *sub;
	struct hrtimer timer;
	struct work_struct poll;
	ktime_t interval, drain_at;
	atomic_t running;
	/* ALSA ring, controller producer, and completed transfer cursors differ. */
	spinlock_t cursor_lock;
	unsigned int pos, peer_pos, slot, partial, stride, limit;
	u16 slots;
	bool transfer_failed;
	/* Absolute playback byte counts, independent of both ring sizes. */
	u64 written, sent, acked, played, clock_base;
	ktime_t started;
	bool ended, capture_active, check_start;
	u32 pending_stop;
	unsigned int prefetched;
	u8 rate;
};
static struct gerda cards[ARRAY_SIZE(window_base)];
static struct device *parent;

/* One exact, explicitly reserved no-map pool. Never use a token as a
 * pointer or create an alias of System RAM. A missing binding is fatal
 * on Gerda, including the one-CPU QEMU fixture.
 */
static void __iomem *map_pool(void)
{
	struct device_node *np;
	int rc;
	struct resource res;
	u32 base = vm ? VM_WINDOW_BASE : window_base[0];
	const char *compatible = vm ? "avh,gerda-pcm-vexpress" : "panasonic,gerda-pcm";

	if (!of_machine_is_compatible("panasonic,gerdac-hwe"))
		return vm ? NULL : ERR_PTR(-ENODEV);
	np = of_find_compatible_node(NULL, NULL, compatible);
	if (!np)
		return ERR_PTR(-ENODEV);
	rc = gerda_reserved_window(np, base, PCM_POOL_SIZE, &res);
	of_node_put(np);
	if (rc)
		return ERR_PTR(rc);
	res.name = "gerda-pcm";
	return devm_ioremap_resource(parent, &res);
}

static size_t write_window(struct gerda *g, unsigned int offset, size_t n,
			   struct iov_iter *iter)
{
	return g->io ? copy_from_iter_toio(g->io + offset, n, iter) :
		       copy_from_iter(g->window + offset, n, iter);
}

static size_t read_window(struct gerda *g, unsigned int offset, size_t n,
			  struct iov_iter *iter)
{
	return g->io ? copy_to_iter_fromio(g->io + offset, n, iter) :
		       copy_to_iter(g->window + offset, n, iter);
}

static void silence(struct gerda *g, unsigned int offset, size_t n)
{
	if (g->io)
		memset_io(g->io + offset, 0, n);
	else
		memset(g->window + offset, 0, n);
}

static int gerda_send(struct gerda *g, u32 addr, u32 len)
{
	struct snd_pcm_runtime *rt = g->sub->runtime;
	bool capture = g->sub->stream == SNDRV_PCM_STREAM_CAPTURE;
	struct gerda_packet packet = {
		.data = { cpu_to_le32(addr), cpu_to_le32(len) },
		.last = addr == END_STREAM,
		.width = 12, .channels = rt->channels, .rate = g->rate,
		.format = rt->format == SNDRV_PCM_FORMAT_S16_LE ? 1 : 2,
		.slots = cpu_to_le16(g->slots),
	};
	int ret;

	/* Capture prepare negotiates 10 ms slots, then START uses ALSA periods. */
	if (capture && addr == PREPARE_STREAM) {
		u32 stride = ALIGN(rt->rate * rt->frame_bits / 800, 64);

		packet.slots = cpu_to_le16(g->size / stride);
	}
	if (!capture && addr == PREPARE_STREAM) {
		u8 dev = g->sub->pcm->device;

		packet.route = !g->id && dev == 3 ? 2 : dev;
	}
	if (capture && addr != PREPARE_STREAM)
		packet.stride = cpu_to_le32(g->stride);
	/* Finish all sample accesses before handing a slot to the peer. */
	if (g->io)
		mb();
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

/* Called with polling stopped. Older data replies can still
 * precede the expected command. Consume them without sleeping between
 * queued records, but bound the entire wait even if a peer keeps sending.
 */
static int wait_for_reply(struct gerda *g, u32 command)
{
	unsigned long end = jiffies + msecs_to_jiffies(250);
	struct gerda_reply reply;

	do {
		int ret = receive(g, &reply);

		if (ret == -EAGAIN)
			usleep_range(500, 1000);
		else if (ret)
			return ret;
		else if (le32_to_cpu(reply.addr) == command)
			return 0;
		else
			cond_resched();
	} while (time_before(jiffies, end));
	return -ETIMEDOUT;
}

/* The ARM trigger at +0x2e58 consumes up to 50 replies before it
 * permits capture polling. Do not publish a position until START arrives.
 * Linux uses sleepable ALSA callbacks instead of the stock delay loops.
 */
static int wait_capture_start(struct gerda *g)
{
	struct gerda_reply reply;
	unsigned int attempt;

	for (attempt = 0; attempt < 50; attempt++) {
		int rc = receive(g, &reply);

		if (!rc && le32_to_cpu(reply.addr) == START_CAPTURE)
			return 0;
		if (rc && rc != -EAGAIN)
			return rc;
		if (rc)
			usleep_range(4000, 5000);
	}
	return -EBUSY;
}

/* STOP and END remain outstanding across DROP, XRUN and suspend. A new
 * prepare can reuse the window only after its owner returns it.
 */
static int last_wait(struct gerda *g)
{
	int rc;

	if (!g->pending_stop)
		return 0;
	rc = wait_for_reply(g, g->pending_stop);
	if (!rc)
		g->pending_stop = 0;
	return rc;
}

/* The stream lock is held. A timed drain can wake at the final sample
 * instead of waiting another entire period. Cancel before publishing
 * the 64-bit deadline to the timer on ARM32. Only .pointer may submit
 * data and END, and ALSA still owns the drain timeout.
 */
static void playback_drain(struct gerda *g)
{
	struct snd_pcm_runtime *rt = g->sub->runtime;
	u64 bytes, seconds;
	u32 rem;

	hrtimer_cancel(&g->timer);
	scoped_guard(spinlock_irqsave, &g->cursor_lock)
		bytes = g->written - g->clock_base;
	seconds = div_u64_rem(div_u64(bytes, rt->frame_bits / 8), rt->rate, &rem);
	g->drain_at = ktime_add(g->started, ktime_set(seconds,
			DIV_ROUND_UP_ULL((u64)rem * NSEC_PER_SEC, rt->rate)));
	hrtimer_start(&g->timer, min(g->drain_at, hrtimer_get_expires(&g->timer)),
		      HRTIMER_MODE_ABS_SOFT);
}

/* Stock playback schedules from .pointer on timer notifications. Capture
 * advances only when the peer has actually filled the next block. */
static void gerda_poll(struct work_struct *work)
{
	struct gerda *g = container_of(work, struct gerda, poll);
	struct snd_pcm_substream *sub = g->sub;
	struct gerda_reply reply;
	u32 addr, len, offset, size = snd_pcm_lib_buffer_bytes(sub);
	int ret;

	if (!atomic_read(&g->running))
		return;
	/* Keep dequeue, position and notification together. A STOP may
	 * otherwise consume the last reply or race a late notification.
	 */
	guard(pcm_stream_lock_irq)(sub);
	if (!atomic_read(&g->running))
		return;
	if (sub->stream == SNDRV_PCM_STREAM_PLAYBACK) {
		if (g->check_start) {
			g->check_start = false;
			if (sub->runtime->state == SNDRV_PCM_STATE_DRAINING)
				playback_drain(g);
			/* A manual START on a partial period must still wait
			 * for its ordinary first tick. Account for a timer
			 * that coalesced with this work while the lock was held.
			 */
			if (ktime_get() < ktime_add(g->started, g->interval))
				return;
		}
		snd_pcm_period_elapsed_under_stream_lock(sub);
		return;
	}
	ret = receive(g, &reply);
	if (ret == -EAGAIN)
		return;
	if (ret)
		goto capture_error;

	addr = le32_to_cpu(reply.addr);
	len = le32_to_cpu(reply.len);
	if (addr >= START_CAPTURE)
		return; /* command acknowledgment */
	offset = addr - window_base[g->id];
	/* The stock producer may span the aligned window end in one reply.
	 * The copy path splits it into two spans, skipping the unused tail.
	 */
	if (!len || offset != g->peer_pos || offset >= g->limit ||
	    len > g->limit || len >= size || !frame_aligned(sub->runtime, len))
		goto capture_error;
	g->peer_pos = (offset + len) % g->limit;
	WRITE_ONCE(g->pos, (g->pos + len) % size);
	/* .text+0xd00 reports every data reply, including sub-period reads.
	 * The validated controller offset and length describe exact progress.
	 * A late short packet is not a missed whole-buffer interrupt. Timestamp
	 * it under the stream lock so snd_pcm_update_hw_ptr0() won't infer an
	 * extra wrap from elapsed jiffies. ALSA still checks actual unread data.
	 */
	if (len < snd_pcm_lib_period_bytes(sub))
		sub->runtime->hw_ptr_jiffies = jiffies;
	snd_pcm_period_elapsed_under_stream_lock(sub);
	return;

capture_error:
	/* A damaged record cannot be skipped without losing slot ownership. */
	snd_pcm_stop(sub, SNDRV_PCM_STATE_XRUN);
}

static enum hrtimer_restart gerda_tick(struct hrtimer *timer)
{
	struct gerda *g = container_of(timer, struct gerda, timer);
	ktime_t now;

	if (!atomic_read(&g->running))
		return HRTIMER_NORESTART;
	/* The stream lock can sleep. Keep the IRQ short, but don't queue
	 * a real-time period behind unrelated normal-priority system work.
	 */
	now = hrtimer_cb_get_time(timer);
	hrtimer_forward(timer, now, g->interval);
	if (g->drain_at > now && g->drain_at < hrtimer_get_expires(timer))
		hrtimer_set_expires(timer, g->drain_at);
	queue_work(system_highpri_wq, &g->poll);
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
	/* The VM peer belongs to this open and may already have exited.
	 * Physical reopens must still fence an unacknowledged stop.
	 */
	if (vm)
		g->pending_stop = 0;
	else if (last_wait(g))
		dev_warn_ratelimited(parent, "card %d still waiting for controller stop\n",
				     g->id);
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
	u32 period = snd_pcm_lib_period_bytes(sub);
	u32 tick_frames = rt->period_size;
	int i, ret;

	gerda_sync_stop(sub);
	ret = last_wait(g);
	if (ret)
		return ret;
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
	g->slots = g->size / g->stride;
	g->limit = g->slots * g->stride;
	g->drain_at = 0;
	g->pos = g->peer_pos = g->slot = g->partial = 0;
	g->transfer_failed = false;
	g->written = g->sent = g->acked = g->played = 0;
	g->prefetched = 0;
	g->ended = false;
	g->capture_active = false;
	/* gerda_hrtimer_capture_prepare halves the frame count before rounding
	 * up to nanoseconds, including for odd-sized ALSA periods.
	 */
	if (sub->stream == SNDRV_PCM_STREAM_CAPTURE)
		tick_frames >>= 1;
	g->interval = ns_to_ktime(DIV_ROUND_UP_ULL((u64)tick_frames * NSEC_PER_SEC,
						 rt->rate));
	if (sub->stream == SNDRV_PCM_STREAM_PLAYBACK && sub->pcm->device == 4)
		g->interval = ms_to_ktime(5);
	/* .text+0x1d28 (playback) and +0x1a38 (capture) negotiate only
	 * from SETUP. A repeat prepare still resets all cursors and timers.
	 */
	if (rt->state != SNDRV_PCM_STATE_SETUP)
		return 0;
	ret = gerda_send(g, PREPARE_STREAM, 0);
	return ret ?: wait_for_reply(g, PREPARE_STREAM);
}

/* Caller holds cursor_lock. The device 4 counter increments by complete
 * 32-bit words per reply, including mono S16_LE (+0x3f8).
 */
static int acknowledge(struct gerda *g, const struct gerda_reply *reply)
{
	u32 address = le32_to_cpu(reply->addr), len = le32_to_cpu(reply->len);

	if (address != window_base[g->id] + g->peer_pos || !len ||
	    len > g->limit - g->peer_pos || len > g->sent - g->acked ||
	    !frame_aligned(g->sub->runtime, len))
		return -EIO;
	g->acked += len;
	g->peer_pos = (g->peer_pos + len) % g->limit;
	if (g->sub->pcm->device == 4)
		g->pos = (g->pos + (len >> 2)) % g->sub->runtime->buffer_size;
	return 0;
}

/* +0x2bec tests bit 2 of the receive result. A PAUSE reply returns 4
 * (+0x450), so the stock trigger rejects it. Other command replies and
 * the end of the polling interval return the timer stop result (zero).
 */
static int pause_playback(struct gerda *g)
{
	unsigned long end = jiffies + msecs_to_jiffies(250);
	struct gerda_reply reply;
	int rc = gerda_send(g, PAUSE_PLAYBACK, 0);

	if (rc)
		return rc;
	do {
		u32 addr;

		rc = receive(g, &reply);
		if (rc == -EAGAIN) {
			usleep_range(500, 1000);
			continue;
		}
		if (rc)
			return rc;
		addr = le32_to_cpu(reply.addr);
		if (addr == PAUSE_PLAYBACK)
			return -EINVAL;
		if (addr == PREPARE_STREAM || addr == STOP_PLAYBACK || addr == END_STREAM)
			return 0;
		scoped_guard(spinlock_irqsave, &g->cursor_lock) {
			if (acknowledge(g, &reply))
				return -EIO;
		}
	} while (time_before(jiffies, end));
	return 0;
}

static int gerda_trigger(struct snd_pcm_substream *sub, int cmd)
{
	struct gerda *g = snd_pcm_substream_chip(sub);
	struct snd_pcm_runtime *rt = sub->runtime;
	bool capture = sub->stream == SNDRV_PCM_STREAM_CAPTURE;
	int ret;

	switch (cmd) {
	case SNDRV_PCM_TRIGGER_START:
	case SNDRV_PCM_TRIGGER_RESUME:
	case SNDRV_PCM_TRIGGER_PAUSE_RELEASE:
		if (capture && cmd == SNDRV_PCM_TRIGGER_PAUSE_RELEASE)
			return 0;
		ret = last_wait(g);
		if (ret)
			return ret;
		if (capture) {
			ret = gerda_send(g, START_CAPTURE, 0);
			if (ret)
				return ret;
			g->peer_pos = g->pos = g->slot = g->partial = 0;
			ret = wait_capture_start(g);
			if (ret)
				return ret;
			g->capture_active = true;
		} else {
			g->clock_base = g->played;
			g->started = ktime_get();
			/* Linux 6.18 clears trigger_master in post_start, so
			 * draining a PREPARED clip gets START alone. Inspect
			 * the committed state once if it has a short tail.
			 */
			g->check_start = cmd == SNDRV_PCM_TRIGGER_START &&
				sub->pcm->device != 4 &&
				snd_pcm_playback_hw_avail(rt) % rt->period_size;
		}
		atomic_set(&g->running, 1);
		hrtimer_start(&g->timer, g->interval, HRTIMER_MODE_REL_SOFT);
		if (!capture && g->check_start)
			queue_work(system_highpri_wq, &g->poll);
		return 0;
	case SNDRV_PCM_TRIGGER_DRAIN:
		/* Device 4 can only advance on a controller reply. */
		if (!capture && sub->pcm->device != 4) {
			g->check_start = false;
			playback_drain(g);
		}
		return 0;
	case SNDRV_PCM_TRIGGER_PAUSE_PUSH:
		if (capture)
			return 0;
		g->check_start = false;
		atomic_set(&g->running, 0);
		hrtimer_cancel(&g->timer);
		ret = pause_playback(g);
		if (ret) {
			/* A failed ALSA pause leaves the stream running. Avoid
			 * hanging it with the timer stopped. Force recovery.
			 */
			scoped_guard(spinlock_irqsave, &g->cursor_lock)
				g->transfer_failed = true;
			atomic_set(&g->running, 1);
			queue_work(system_highpri_wq, &g->poll);
		}
		return ret;
	case SNDRV_PCM_TRIGGER_SUSPEND:
	case SNDRV_PCM_TRIGGER_STOP:
		atomic_set(&g->running, 0);
		if (g->pending_stop || (capture && !g->capture_active))
			return 0;
		if (!capture && (cmd == SNDRV_PCM_TRIGGER_SUSPEND || g->ended ||
		    (sub->runtime->state != SNDRV_PCM_STATE_RUNNING &&
		     sub->runtime->state != SNDRV_PCM_STATE_DRAINING)))
			return 0;
		/* Even a failed submit does not give Linux ownership back.
		 * Leave the fence in place until a matching reply arrives.
		 */
		g->pending_stop = capture ? END_STREAM : STOP_PLAYBACK;
		g->capture_active = false;
		return gerda_send(g, g->pending_stop, 0);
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
		int ret = receive(g, &reply);

		if (ret == -EAGAIN)
			break;
		if (ret)
			return ret;
		if (le32_to_cpu(reply.addr) < START_CAPTURE && acknowledge(g, &reply))
			return -EIO;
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
		return g->pos;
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
				if (g->sent + g->stride - g->acked > g->limit)
					return SNDRV_PCM_POS_XRUN;
				silence(g, g->slot + tail, g->stride - tail);
				if (submit_playback(g, g->sent + g->stride, 1))
					return SNDRV_PCM_POS_XRUN;
			}
			if (gerda_send(g, END_STREAM, 0))
				return SNDRV_PCM_POS_XRUN;
			g->ended = true;
			g->pending_stop = END_STREAM;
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
	u32 cursor, first, space, tail;
	u64 before;

	scoped_guard(spinlock_irqsave, &g->cursor_lock) {
		if (g->transfer_failed || g->ended)
			return -EPIPE;
		before = g->written;
		if (before + bytes - g->acked > g->limit)
			return -EAGAIN;
		cursor = ring_pos(before, g->limit);
		space = g->limit - (before + bytes - g->acked);
	}
	first = min_t(unsigned long, bytes, g->limit - cursor);
	if (write_window(g, cursor, first, iter) != first ||
	    write_window(g, 0, bytes - first, iter) != bytes - first)
		return -EFAULT;
	/* gerda_pcm_playback_copy clears to the next boundary as soon as a
	 * write enters a slot. Never clear bytes still owned by the peer.
	 */
	tail = (cursor + bytes) % g->limit;
	if (!cursor || bytes >= g->stride - cursor % g->stride)
		silence(g, tail, min(space, g->stride - tail % g->stride));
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
	if (g->io)
		rmb();
	if (read_window(g, cursor, first, iter) != first ||
	    read_window(g, 0, bytes - first, iter) != bytes - first) {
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
	silence(g, offset, first);
	silence(g, 0, bytes - first);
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

/* QEMU controller peer. Root-only, limited to the simulated slot range. */
static ssize_t peer_read(struct file *file, char __user *buf, size_t n, loff_t *pos)
{
	struct gerda *g = container_of(file->private_data, struct gerda, peer);

	if (g->id >= 3)
		return -EINVAL;
	if (!g->io)
		return simple_read_from_buffer(buf, n, pos, g->window, g->size);
	if (*pos < 0)
		return -EINVAL;
	if (*pos >= g->size)
		return 0;
	n = min_t(size_t, n, g->size - *pos);
	if (copy_to_user_fromio(buf, g->io + *pos, n))
		return -EFAULT;
	*pos += n;
	return n;
}

static ssize_t peer_write(struct file *file, const char __user *buf, size_t n,
			  loff_t *pos)
{
	struct gerda *g = container_of(file->private_data, struct gerda, peer);

	if (g->id < 3)
		return -EINVAL;
	if (!g->io)
		return simple_write_to_buffer(g->window, g->size, pos, buf, n);
	if (*pos < 0)
		return -EINVAL;
	if (*pos >= g->size)
		return 0;
	n = min_t(size_t, n, g->size - *pos);
	if (copy_from_user_toio(g->io + *pos, buf, n))
		return -EFAULT;
	wmb();
	*pos += n;
	return n;
}

static const struct file_operations peer_ops = {
	.owner = THIS_MODULE,
	.read = peer_read,
	.write = peer_write,
	.llseek = default_llseek,
};

static int create_card(struct gerda *g, int id, void __iomem *pool)
{
	bool capture = id >= 3;
	unsigned int dev;
	char name[16];
	int ret;

	g->id = id;
	spin_lock_init(&g->cursor_lock);
	g->size = capture ? SZ_512K : SZ_1M;
	if (pool) {
		u32 offset = window_base[id] - window_base[0];

		if (offset > PCM_POOL_SIZE - g->size)
			return -EINVAL;
		g->io = pool + offset;
	} else {
		g->window = vzalloc(g->size);
		if (!g->window)
			return -ENOMEM;
	}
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
		/* Trigger handshakes can sleep. Timer callbacks only queue work. */
		pcm->nonatomic = true;
		pcm->private_data = g;
		strscpy(pcm->name, "gerda-pcm pcm");
		snd_pcm_set_ops(pcm, capture ? SNDRV_PCM_STREAM_CAPTURE :
				SNDRV_PCM_STREAM_PLAYBACK, &ops);
	}
	if (!vm)
		return snd_card_register(g->card);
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
	void __iomem *pool;
	int i, ret;

	if (vm != of_machine_is_compatible("arm,vexpress,v2p-ca9") ||
	    vm != isc_is_loopback())
		return -ENODEV;
	parent = root_device_register("gerda-pcm");
	if (IS_ERR(parent))
		return PTR_ERR(parent);
	pool = map_pool();
	if (IS_ERR(pool)) {
		root_device_unregister(parent);
		return PTR_ERR(pool);
	}
	for (i = 0; i < ARRAY_SIZE(cards); i++) {
		ret = create_card(&cards[i], i, pool);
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
MODULE_DESCRIPTION("Gerda ALSA PCM and ISC transport with separate VExpress fixtures");
