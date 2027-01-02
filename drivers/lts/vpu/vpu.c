// SPDX-License-Identifier: GPL-2.0-only
// Gerda VDI endpoint. VExpress uses isolated RAM and a synthetic IRQ.
#include <linux/bitmap.h>
#include <linux/capability.h>
#include <linux/fs.h>
#include <linux/gerda-controls.h>
#include <linux/interrupt.h>
#include <linux/io.h>
#include <linux/irq.h>
#include <linux/irqdesc.h>
#include <linux/kref.h>
#include <linux/miscdevice.h>
#include <linux/mm.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/of_irq.h>
#include <linux/slab.h>
#include <linux/uaccess.h>
#include <linux/vmalloc.h>
#include <linux/wait.h>
#include "gerda-memory.h"

#define ALLOCATE 0x5600
#define RELEASE  0x5601
#define WAIT_IRQ 0x5602
#define CLOCK    0x5603
#define HW_RESET 0x5604
#define POOL     0x5605
#define COMMON   0x5606
#define UNUSED   0x5607
#define VIDEO_INFO 0x5608
#define OPEN_CTX 0x5609
#define CLOSE_CTX 0x560a
#define COUNT_CTX 0x560b
#define EFUSE    0x560c
#define REGS     0
#define VIDEO_SIZE (3 * SZ_1M)
#define VIDEO_UNITS (VIDEO_SIZE / SZ_16K)
#define POOL_MAX SZ_8M
#define INT_CLEAR  (0x0c / sizeof(u32))
#define INT_STATUS (0x10 / sizeof(u32))
#define CLK_MASK   0x180U

/* Fixture addresses only. The VDI-facing offsets remain opaque tokens. */
#define VM_VIDEO   0x6a800000
#define VM_REGS    0x48008000
#define VM_CLOCK   0x48006010

/* .init.text+0x1dc and vmem_init+0x10. The stock allocator rounds
 * its start up without subtracting the prefix from the available bytes.
 * Never use the partially backed final unit on a physical binding.
 */
#define STOCK_VIDEO 0xa539dc00U
#define HW_VIDEO    ALIGN(STOCK_VIDEO, SZ_16K)
#define HW_BYTES    round_down(STOCK_VIDEO + VIDEO_SIZE - HW_VIDEO, SZ_16K)
#define HW_REGS     0x9c170000
#define HW_CLOCK    0x9c011010
#define HW_GATE     0x9c010004
#define HW_EFUSE    0x9c016300
#define HW_IRQ      233
#define INSTANCE_BYTES 131252
#define INSTANCE_STRIDE SZ_32K
#define INSTANCE_COUNT  SZ_128K
#define MUTEX_DESTROYED 0xdead10cc

struct buffer {
	u32 size, offset, cookie, user;
};
struct instance {
	u32 core, index, count;
};
struct firmware {
	u32 size, core, reg_offset;
	u16 words[512];
};
struct region {
	struct list_head node;
	struct kref ref;
	struct file *owner;
	struct buffer desc;
	unsigned int kind;
	bool abandoned;
	void *mem;
};
static bool vm;
module_param(vm, bool, 0400);
static bool allow_efuse;
module_param(allow_efuse, bool, 0400);
MODULE_PARM_DESC(allow_efuse, "Permit the stock physical efuse gate write on query");
static unsigned int firmware_bytes;
module_param(firmware_bytes, uint, 0444);
static DEFINE_MUTEX(lock);
static LIST_HEAD(regions);
static struct file *contexts[4];
static unsigned int users;
/* Physical VDI packets carry DMA addresses. Only the VM uses tokens. */
static struct buffer video = {
	.size = VIDEO_SIZE, .offset = SZ_1M, .cookie = SZ_1M,
};
static DECLARE_BITMAP(video_used, VIDEO_UNITS);
static DEFINE_SPINLOCK(video_lock);
static struct firmware staged;
static bool clock_enabled;
module_param(clock_enabled, bool, 0444);
static unsigned int clock_word;
module_param(clock_word, uint, 0444);
static u32 *registers;
static void __iomem *video_io, *regs_io, *clock_io;
static bool shared_clock;
static void __iomem *gate_io, *efuse_io;
static u32 vm_gate;
static int vpu_irq;
static bool irq_armed;
static DECLARE_WAIT_QUEUE_HEAD(irq_wait);
static atomic_t irq_pending = ATOMIC_INIT(0);
static struct fasync_struct *subscribers;

/*
 * 8.11 vpu_irq_handler, .text+0x704. Acknowledge the staged core when
 * status is set, then notify subscribers and latch one event for WAIT_IRQ.
 * The reason at +0x174 belongs to the codec and libvpu, never to us.
 */
static irqreturn_t vpu_interrupt(int irq, void *cookie)
{
	if (READ_ONCE(firmware_bytes)) {
		if (regs_io) {
			if (readl(regs_io + 0x10))
				writel(1, regs_io + 0x0c);
		} else if (READ_ONCE(registers[INT_STATUS])) {
			WRITE_ONCE(registers[INT_CLEAR], 1);
		}
	}
	kill_fasync(&subscribers, SIGIO, POLL_IN);
	atomic_set_release(&irq_pending, 1);
	wake_up_interruptible(&irq_wait);
	return IRQ_HANDLED;
}

/* VExpress-only stimulus. Use Linux IRQ dispatch without claiming a GIC
 * line or manufacturing a codec result. The lock pins the register shadow
 * until generic_handle_irq_safe() returns from the synchronous handler.
 */
static ssize_t vm_irq_store(struct device *dev, struct device_attribute *attr,
			    const char *buf, size_t len)
{
	int rc;

	if (!sysfs_streq(buf, "1"))
		return -EINVAL;
	guard(mutex)(&lock);
	if (!users)
		return -ENODEV;
	rc = generic_handle_irq_safe(vpu_irq);
	return rc ? rc : (ssize_t)len;
}
static DEVICE_ATTR_WO(vm_irq);
static struct attribute *vpu_attrs[] = {
	&dev_attr_vm_irq.attr, NULL,
};
ATTRIBUTE_GROUPS(vpu);

static int vpu_fasync(int fd, struct file *f, int on)
{
	return fasync_helper(fd, f, on, &subscribers);
}

/* 8.11 vmem_alloc uses the shortest fitting free extent, then the lowest
 * index. A bitmap over 192 units also coalesces adjacent frees implicitly.
 */
static u32 video_allocate(u32 size)
{
	unsigned long first, end, best = 0, span = VIDEO_UNITS + 1;
	u32 units = DIV_ROUND_UP(size, SZ_16K);

	guard(spinlock)(&video_lock);
	for_each_clear_bitrange(first, end, video_used, video.size / SZ_16K) {
		if (end - first >= units && end - first < span) {
			span = end - first;
			best = first;
			if (span == units)
				break;
		}
	}
	if (span > VIDEO_UNITS)
		return 0;
	bitmap_set(video_used, best, units);
	return video.offset + best * SZ_16K;
}

static void reclaim(struct kref *ref)
{
	struct region *r = container_of(ref, struct region, ref);

	vfree(r->mem);
	/* VDI may release before unmapping. Pin the token until the last VMA
	 * closes, including when close runs outside the ioctl mutex.
	 */
	if (r->kind == ALLOCATE || r->kind == COMMON) {
		guard(spinlock)(&video_lock);
		bitmap_clear(video_used, (r->desc.offset - video.offset) / SZ_16K,
			     DIV_ROUND_UP(r->desc.size, SZ_16K));
	}
	kfree(r);
}

static void detach(struct region *r)
{
	list_del(&r->node);
	kref_put(&r->ref, reclaim);
}

/* Never expose a kernel pointer in the VDI cookie or instance pool token. */
static struct region *reserve(struct file *owner, unsigned int kind, u32 size)
{
	struct region *r;

	if (!size || (kind == POOL && size > POOL_MAX))
		return ERR_PTR(-EINVAL);
	if (kind != POOL && size > video.size)
		return ERR_PTR(-ENOMEM);
	r = kzalloc(sizeof(*r), GFP_KERNEL);
	if (!r)
		return ERR_PTR(-ENOMEM);
	kref_init(&r->ref);
	r->owner = owner;
	r->kind = kind;
	r->desc.size = size;
	if (kind == POOL) {
		/* The factory instance pool is vmalloc'ed outside s_video_memory. */
		r->desc.offset = SZ_1M + VIDEO_SIZE;
	} else if (kind != REGS) {
		r->desc.offset = video_allocate(size);
		if (!r->desc.offset) {
			kfree(r);
			return ERR_PTR(-ENOMEM);
		}
	}
	r->desc.cookie = r->desc.offset;
	if (video_io && kind != POOL) {
		/* Do not expose pages left by a detached file. Its video units
		 * remain busy until its last mapping has been torn down.
		 */
		void __iomem *ptr = kind == REGS ? regs_io :
			video_io + (r->desc.offset - video.offset);

		/* Never clear live hardware registers at open. */
		if (vm || kind != REGS) {
			memset_io(ptr, 0, PAGE_ALIGN(size));
			wmb();
		}
	} else {
		r->mem = vmalloc_user(PAGE_ALIGN(size));
		if (!r->mem) {
			kref_put(&r->ref, reclaim);
			return ERR_PTR(-ENOMEM);
		}
	}
	list_add_tail(&r->node, &regions);
	return r;
}

static long buffers(struct file *f, unsigned int cmd, void __user *arg)
{
	struct buffer b;
	struct region *r;

	if (cmd == RELEASE && copy_from_user(&b, arg, sizeof(b)))
		return -EFAULT;
	list_for_each_entry(r, &regions, node) {
		if (cmd == RELEASE && r->owner == f && b.offset == r->desc.offset &&
		    b.cookie == r->desc.cookie && b.size == r->desc.size) {
			/* VDI releases the token before munmap. Keep live VMAs pinned. */
			detach(r);
			return 0;
		}
		/* Repeat queries return the existing descriptor without reading
		 * a size from the caller (.text+0x1ce4 and .text+0x1d0c).
		 */
		if ((cmd == COMMON || cmd == POOL) && r->kind == cmd)
			return copy_to_user(arg, &r->desc, sizeof(b)) ? -EFAULT : 0;
	}
	if (cmd == RELEASE)
		return -ENOENT;
	if (copy_from_user(&b, arg, sizeof(b)))
		return -EFAULT;
	r = reserve(cmd == ALLOCATE ? f : NULL, cmd, b.size);
	/* .text+0x1610 reports a failed common buffer allocation as EFAULT.
	 * The private allocation path uses ENOMEM for the same failure.
	 */
	if (cmd == COMMON && PTR_ERR_OR_ZERO(r) == -ENOMEM)
		return -EFAULT;
	if (IS_ERR(r))
		return PTR_ERR(r);
	if (copy_to_user(arg, &r->desc, sizeof(b))) {
		detach(r);
		return -EFAULT;
	}
	return 0;
}

static long instances(struct file *f, unsigned int cmd, void __user *arg)
{
	struct instance i;
	unsigned int n;

	if (copy_from_user(&i, arg, sizeof(i)))
		return -EFAULT;
	if (i.core || (cmd != COUNT_CTX && i.index >= ARRAY_SIZE(contexts)))
		return -EINVAL;
	if (cmd == OPEN_CTX && contexts[i.index])
		return -EBUSY;
	if (cmd == CLOSE_CTX && contexts[i.index] != f)
		return -ENOENT;
	i.count = 0;
	for (n = 0; n < ARRAY_SIZE(contexts); n++)
		i.count += contexts[n] != NULL;
	i.count += (cmd == OPEN_CTX) - (cmd == CLOSE_CTX);
	if (copy_to_user(arg, &i, sizeof(i)))
		return -EFAULT;
	if (cmd != COUNT_CTX)
		contexts[i.index] = cmd == OPEN_CTX ? f : NULL;
	return 0;
}

/* Stock 0x560c returns the written gate word and separately stores
 * bank+0x6300 through the argument. No efuse programming operation.
 */
static long read_efuse(u32 __user *out)
{
	u32 gate, value = 0;

	if (!out || !access_ok(out, sizeof(*out)))
		return -EFAULT;
	if (vm) {
		vm_gate |= BIT(15);
		gate = vm_gate;
	} else {
		if (!allow_efuse || !capable(CAP_SYS_RAWIO))
			return -EPERM;
		gate = readl(gate_io) | BIT(15);
		writel(gate, gate_io);
		readl(gate_io);
		value = readl(efuse_io);
	}
	return put_user(value, out) ? -EFAULT : (long)gate;
}

static long vpu_ioctl(struct file *f, unsigned int cmd, unsigned long data)
{
	void __user *arg = (void __user *)data;
	u32 value;

	if (!vm && !capable(CAP_SYS_RAWIO))
		return -EPERM;
	/* 8.11 .text+0x1910 takes milliseconds by value, unlike CLOCK. Never
	 * hold the allocation mutex over a sleep. One IRQ releases one waiter.
	 */
	if (cmd == WAIT_IRQ) {
		long left = wait_event_interruptible_timeout(irq_wait,
			atomic_xchg(&irq_pending, 0), msecs_to_jiffies((u32)data));

		if (left < 0)
			return left;
		return left ? 0 : -ETIME;
	}
	guard(mutex)(&lock);
	switch (cmd) {
	case ALLOCATE:
	case RELEASE:
	case POOL:
	case COMMON:
		return buffers(f, cmd, arg);
	case VIDEO_INFO:
		return copy_to_user(arg, &video, sizeof(video)) ? -EFAULT : 0;
	case OPEN_CTX:
	case CLOSE_CTX:
	case COUNT_CTX:
		return instances(f, cmd, arg);
	case CLOCK:
		if (get_user(value, (u32 __user *)arg))
			return -EFAULT;
		/* Match the read/modify/write at stock clock bank +0x1010. */
		if (shared_clock) {
			WRITE_ONCE(clock_word, gerda_vpu_clock_set(!!value));
		} else if (clock_io) {
			u32 word = readl(clock_io);

			writel(value ? word | CLK_MASK : word & ~CLK_MASK, clock_io);
			WRITE_ONCE(clock_word, readl(clock_io));
		} else {
			WRITE_ONCE(clock_word, value ? clock_word | CLK_MASK :
				   clock_word & ~CLK_MASK);
		}
		WRITE_ONCE(clock_enabled, !!value);
		return 0;
	case HW_RESET:
	case UNUSED:
		/* .text+0x1468 and +0x1474 both reach return 0. */
		return 0;
	case EFUSE:
		return read_efuse(arg);
	default:
		return -ENOTTY;
	}
}

static void map_open(struct vm_area_struct *area)
{
	struct region *r = area->vm_private_data;

	kref_get(&r->ref);
}

static void map_close(struct vm_area_struct *area)
{
	struct region *r = area->vm_private_data;

	kref_put(&r->ref, reclaim);
}

static const struct vm_operations_struct map_ops = {
	.open = map_open, .close = map_close,
};

/* libvpu holds its process-shared mutex from IssueSeqInit until Complete.
 * Its trylock loop at 0x1649c can otherwise outlive the dead owner even
 * when the only remaining file is a diagnostic fd. Only a fresh VM mapping
 * may restart this pool. Never edit a live pthread mutex, or assume an
 * abandoned command has stopped on a physical engine.
 */
static void restart_idle_pool(struct region *r)
{
	unsigned int i;

	if (!vm || !r->abandoned || kref_read(&r->ref) != 1)
		return;
	for (i = 0; i < ARRAY_SIZE(contexts); i++)
		if (contexts[i])
			return;
	/* The list reference is the only one left. The ioctl mutex excludes
	 * new mappings and contexts. Let vdi_init initialize both mutexes.
	 */
	memset(r->mem, 0, INSTANCE_BYTES);
	r->abandoned = false;
}

static int vpu_mmap(struct file *f, struct vm_area_struct *area)
{
	struct region *r;
	int rc;

	if (!vm && !capable(CAP_SYS_RAWIO))
		return -EPERM;
	if (!(area->vm_flags & VM_SHARED) || (area->vm_flags & VM_EXEC))
		return -EINVAL;
	vm_flags_clear(area, VM_MAYEXEC);
	guard(mutex)(&lock);
	list_for_each_entry(r, &regions, node) {
		if (area->vm_pgoff != r->desc.offset >> PAGE_SHIFT ||
		    (r->owner && r->owner != f) ||
		    area->vm_end - area->vm_start != PAGE_ALIGN(r->desc.size))
			continue;
		if (r->mem) {
			if (r->kind == POOL)
				restart_idle_pool(r);
			rc = remap_vmalloc_range(area, r->mem, 0);
		} else {
			u32 start = r->kind == REGS ? (vm ? VM_REGS : HW_REGS) :
				(vm ? VM_VIDEO : HW_VIDEO) + (r->desc.offset - video.offset);

			/* Only this file's exact live allocation reaches here. */
			vm_flags_set(area, VM_IO | VM_DONTEXPAND | VM_DONTDUMP);
			area->vm_page_prot = r->kind == REGS ?
				pgprot_noncached(area->vm_page_prot) :
				pgprot_writecombine(area->vm_page_prot);
			rc = io_remap_pfn_range(area, area->vm_start, start >> PAGE_SHIFT,
						PAGE_ALIGN(r->desc.size), area->vm_page_prot);
		}
		if (rc)
			return rc;
		area->vm_ops = &map_ops;
		area->vm_private_data = r;
		map_open(area);
		return 0;
	}
	return -EINVAL;
}

/* The PM record is a copy of the first 512 firmware words for resume. */
static ssize_t vpu_write(struct file *f, const char __user *buf, size_t len, loff_t *pos)
{
	struct firmware fw;

	if (!vm && !capable(CAP_SYS_RAWIO))
		return -EPERM;
	if (len != sizeof(fw))
		return -EINVAL;
	if (copy_from_user(&fw, buf, len))
		return -EFAULT;
	if (fw.size != len || fw.core || fw.reg_offset)
		return -EINVAL;
	guard(mutex)(&lock);
	staged = fw;
	WRITE_ONCE(firmware_bytes, len);
	if (!vm && !irq_armed) {
		enable_irq(vpu_irq);
		irq_armed = true;
	}
	return len;
}

static int vpu_open(struct inode *inode, struct file *f)
{
	struct region *r;

	if (!vm && !capable(CAP_SYS_RAWIO))
		return -EPERM;
	guard(mutex)(&lock);
	if (!users) {
		r = reserve(NULL, REGS, SZ_16K);
		if (IS_ERR(r))
			return PTR_ERR(r);
		registers = r->mem;
	}
	users++;
	return 0;
}

/* .text+0x12c4..0x1318 repairs shared libvpu state when a process
 * disappears with a context still open. Only the verified pool layout
 * has these fields. Shared state can also be modified by userspace.
 */
static void abandon_instance(unsigned int index)
{
	struct region *r;

	list_for_each_entry(r, &regions, node) {
		u32 *count, *tail, active;
		unsigned int i;

		if (r->kind != POOL || r->desc.size != INSTANCE_BYTES)
			continue;
		r->abandoned = true;
		WRITE_ONCE(*(u32 *)(r->mem + index * INSTANCE_STRIDE), 0);
		count = r->mem + INSTANCE_COUNT;
		active = READ_ONCE(*count);
		if (active)
			WRITE_ONCE(*count, active - 1);
		tail = r->mem + INSTANCE_BYTES - 16;
		for (i = 0; i < 4; i++)
			WRITE_ONCE(tail[i], MUTEX_DESTROYED);
		return;
	}
}

static ssize_t vpu_read(struct file *f, char __user *buf, size_t len, loff_t *pos)
{
	return -EPERM; /* .text+0x110 returns -1 */
}

static int vpu_release(struct inode *inode, struct file *f)
{
	struct region *r, *next;
	unsigned int i;

	vpu_fasync(-1, f, 0);
	guard(mutex)(&lock);
	users--;
	for (i = 0; i < ARRAY_SIZE(contexts); i++)
		if (contexts[i] == f) {
			abandon_instance(i);
			contexts[i] = NULL;
		}
	list_for_each_entry_safe(r, next, &regions, node)
		if (!users || r->owner == f)
			detach(r);
	if (!users) {
		if (irq_armed) {
			disable_irq(vpu_irq);
			irq_armed = false;
		}
		memzero_explicit(&staged, sizeof(staged));
		WRITE_ONCE(firmware_bytes, 0);
		if (vm && clock_io)
			writel(readl(clock_io) & ~CLK_MASK, clock_io);
		vm_gate = 0;
		WRITE_ONCE(clock_enabled, false);
		WRITE_ONCE(clock_word, 0);
		registers = NULL;
		atomic_set(&irq_pending, 0);
	}
	return 0;
}

static const struct file_operations vpu_ops = {
	.owner = THIS_MODULE, .open = vpu_open, .release = vpu_release,
	.mmap = vpu_mmap, .unlocked_ioctl = vpu_ioctl, .write = vpu_write,
	.fasync = vpu_fasync, .read = vpu_read,
};
static struct miscdevice vpu_dev = {
	.minor = MISC_DYNAMIC_MINOR, .name = "vpu", .fops = &vpu_ops, .mode = 0600,
};

/* Map just the words the stock code touches in the shared system bank. */
struct vpu_window {
	u32 address, bytes;
	void __iomem **base;
	const char *name;
};
static const struct vpu_window hw_windows[] = {
	{ HW_REGS, SZ_16K, &regs_io, "gerda-vpu-regs" },
	{ HW_CLOCK, 4, &clock_io, "gerda-vpu-clock" },
	{ HW_GATE, 4, &gate_io, "gerda-vpu-gate" },
	{ HW_EFUSE, 4, &efuse_io, "gerda-vpu-efuse" },
};
static const struct vpu_window vm_windows[] = {
	{ VM_REGS, SZ_16K, &regs_io, "gerda-vpu-regs" },
	{ VM_CLOCK, 4, &clock_io, "gerda-vpu-clock" },
};

static void drop_windows(void)
{
	const struct vpu_window *windows = vm ? vm_windows : hw_windows;
	unsigned int i = vm ? ARRAY_SIZE(vm_windows) : ARRAY_SIZE(hw_windows);

	if (shared_clock) {
		gerda_vpu_clock_put();
		shared_clock = false;
	}
	while (i--) {
		const struct vpu_window *w = &windows[i];

		if (*w->base) {
			iounmap(*w->base);
			*w->base = NULL;
			release_mem_region(w->address, w->bytes);
		}
	}
	if (video_io) {
		iounmap(video_io);
		video_io = NULL;
		release_mem_region(vm ? VM_VIDEO : HW_VIDEO, video.size);
	}
}

static int __init map_windows(void)
{
	const struct vpu_window *windows = vm ? vm_windows : hw_windows;
	unsigned int i, count = vm ? ARRAY_SIZE(vm_windows) : ARRAY_SIZE(hw_windows);
	struct device_node *np __free(device_node) = of_find_compatible_node(NULL, NULL,
		vm ? "avh,gerda-vpu-vexpress" : "panasonic,gerda-vpu");
	u32 base = vm ? VM_VIDEO : HW_VIDEO;
	struct resource res;
	int rc;

	if (!np || !of_device_is_available(np))
		return -ENODEV;
	rc = gerda_reserved_window(np, base, video.size, &res);
	if (rc)
		return rc;
	if (of_property_count_u32_elems(np, "reg") != 2 * count)
		return -EINVAL;
	for (i = 0; i < count; i++) {
		const struct vpu_window *w = &windows[i];

		if (of_address_to_resource(np, i, &res) || res.start != w->address ||
		    resource_size(&res) != w->bytes ||
		    region_intersects(w->address, w->bytes, IORESOURCE_SYSTEM_RAM,
				      IORES_DESC_NONE) != REGION_DISJOINT)
			return -EINVAL;
	}
	if (!vm) {
		struct irq_data *data;

		if (of_irq_count(np) != 1)
			return -EINVAL;
		vpu_irq = of_irq_get(np, 0);
		if (vpu_irq <= 0)
			return vpu_irq ?: -EINVAL;
		data = irq_get_irq_data(vpu_irq);
		if (!data || irqd_to_hwirq(data) != HW_IRQ ||
		    irqd_get_trigger_type(data) != IRQ_TYPE_LEVEL_HIGH)
			return -EINVAL;
	}
	if (!request_mem_region(base, video.size, "gerda-vpu-video"))
		return -EBUSY;
	video_io = ioremap_wc(base, video.size);
	if (!video_io) {
		release_mem_region(base, video.size);
		return -ENOMEM;
	}
	for (i = 0; i < count; i++) {
		const struct vpu_window *w = &windows[i];
		void __iomem *io;

		if (!vm && !allow_efuse && (w->base == &gate_io || w->base == &efuse_io))
			continue;
		if (!vm && w->base == &clock_io) {
			rc = gerda_vpu_clock_get();
			if (rc)
				return rc;
			shared_clock = true;
			continue;
		}
		io = of_io_request_and_map(np, i, w->name);
		if (IS_ERR(io))
			return PTR_ERR(io);
		*w->base = io;
	}
	return 0;
}

static int __init vpu_init(void)
{
	int rc;

	static_assert(sizeof(struct firmware) == 0x40c);
	static_assert(HW_VIDEO == 0xa53a0000 && HW_BYTES == 191 * SZ_16K);
	if (vm != of_machine_is_compatible("arm,vexpress,v2p-ca9"))
		return -ENODEV;
	if (!vm) {
		if (!of_machine_is_compatible("panasonic,gerdac-hwe"))
			return -ENODEV;
		video = (struct buffer){ .size = HW_BYTES, .offset = HW_VIDEO, .cookie = HW_VIDEO };
	}
	firmware_bytes = 0;
	if (of_machine_is_compatible("panasonic,gerdac-hwe")) {
		rc = map_windows();
		if (rc)
			goto unmap;
	}
	if (vm) {
		vpu_dev.groups = vpu_groups;
		vpu_irq = __irq_alloc_descs(-1, 1, 1, NUMA_NO_NODE, NULL, NULL);
		if (vpu_irq < 0) {
			rc = vpu_irq;
			goto unmap;
		}
		irq_set_chip_and_handler(vpu_irq, &dummy_irq_chip, handle_simple_irq);
		irq_clear_status_flags(vpu_irq, IRQ_NOREQUEST);
	}
	/* An unarmed core cannot acknowledge a level interrupt. */
	rc = request_irq(vpu_irq, vpu_interrupt, vm ? IRQF_NO_THREAD : IRQF_NO_AUTOEN,
			 vm ? "avh-vpu-vm" : "gerda-vpu", &vpu_dev);
	if (rc)
		goto release_desc;
	rc = misc_register(&vpu_dev);
	if (!rc)
		return 0;
	free_irq(vpu_irq, &vpu_dev);
release_desc:
	if (vm)
		irq_free_desc(vpu_irq);
unmap:
	drop_windows();
	return rc;
}

static void __exit vpu_exit(void)
{
	misc_deregister(&vpu_dev);
	free_irq(vpu_irq, &vpu_dev);
	if (vm)
		irq_free_desc(vpu_irq);
	drop_windows();
}

module_init(vpu_init);
module_exit(vpu_exit);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("Gerda VDI buffers, PM and interrupt ABI with optional VExpress fixture");
