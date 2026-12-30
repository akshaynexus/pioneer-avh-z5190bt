// SPDX-License-Identifier: GPL-2.0-only
// ARM VDI compatibility endpoint for a VExpress VM. No MMIO or executable firmware.
#include <linux/fs.h>
#include <linux/kref.h>
#include <linux/miscdevice.h>
#include <linux/mm.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/slab.h>
#include <linux/uaccess.h>
#include <linux/vmalloc.h>

#define ALLOCATE 0x5600
#define RELEASE  0x5601
#define WAIT_IRQ 0x5602
#define CLOCK    0x5603
#define POOL     0x5605
#define COMMON   0x5606
#define OPEN_CTX 0x5609
#define CLOSE_CTX 0x560a
#define COUNT_CTX 0x560b
#define EFUSE    0x560c
#define REGS     0
#define MAX_BUFFER SZ_8M
#define MAX_TOTAL  SZ_32M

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
	void *mem;
};
static bool vm;
module_param(vm, bool, 0400);
static unsigned int firmware_bytes;
module_param(firmware_bytes, uint, 0444);
static DEFINE_MUTEX(lock);
static LIST_HEAD(regions);
static struct file *contexts[4];
static unsigned int users;
static u32 next_token = SZ_1M;
static atomic_t bytes;
static struct firmware staged;
static bool clock_enabled;
module_param(clock_enabled, bool, 0444);

static void reclaim(struct kref *ref)
{
	struct region *r = container_of(ref, struct region, ref);

	vfree(r->mem);
	atomic_sub(PAGE_ALIGN(r->desc.size), &bytes);
	kfree(r);
}

static void detach(struct region *r)
{
	list_del(&r->node);
	kref_put(&r->ref, reclaim);
}

/* Token values are page aligned for stock mmap2. Never publish physical addresses. */
static struct region *reserve(struct file *owner, unsigned int kind, u32 size)
{
	struct region *r;
	u32 len;

	if (!size || size > MAX_BUFFER)
		return ERR_PTR(-EINVAL);
	len = PAGE_ALIGN(size);
	if (atomic_read(&bytes) + len > MAX_TOTAL || next_token > INT_MAX - len)
		return ERR_PTR(-ENOMEM);
	r = kzalloc(sizeof(*r), GFP_KERNEL);
	if (!r)
		return ERR_PTR(-ENOMEM);
	r->mem = vmalloc_user(len);
	if (!r->mem) {
		kfree(r);
		return ERR_PTR(-ENOMEM);
	}
	kref_init(&r->ref);
	atomic_add(len, &bytes);
	r->owner = owner;
	r->kind = kind;
	r->desc.size = size;
	if (kind != REGS) {
		r->desc.offset = next_token;
		r->desc.cookie = next_token;
		next_token += len;
	}
	list_add_tail(&r->node, &regions);
	return r;
}

static long buffers(struct file *f, unsigned int cmd, void __user *arg)
{
	struct buffer b;
	struct region *r;

	if (copy_from_user(&b, arg, sizeof(b)))
		return -EFAULT;
	list_for_each_entry(r, &regions, node) {
		if (cmd == RELEASE && r->owner == f && b.offset == r->desc.offset &&
		    b.cookie == r->desc.cookie && b.size == r->desc.size) {
			/* VDI releases the token before munmap. Keep live VMAs pinned. */
			detach(r);
			return 0;
		}
		if ((cmd == COMMON || cmd == POOL) && r->kind == cmd) {
			if (b.size != r->desc.size)
				return -EINVAL;
			return copy_to_user(arg, &r->desc, sizeof(b)) ? -EFAULT : 0;
		}
	}
	if (cmd == RELEASE)
		return -ENOENT;
	r = reserve(cmd == ALLOCATE ? f : NULL, cmd, b.size);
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

static long vpu_ioctl(struct file *f, unsigned int cmd, unsigned long data)
{
	void __user *arg = (void __user *)data;
	u32 value;

	guard(mutex)(&lock);
	switch (cmd) {
	case ALLOCATE:
	case RELEASE:
	case POOL:
	case COMMON:
		return buffers(f, cmd, arg);
	case OPEN_CTX:
	case CLOSE_CTX:
	case COUNT_CTX:
		return instances(f, cmd, arg);
	case CLOCK:
		if (get_user(value, (u32 __user *)arg))
			return -EFAULT;
		clock_enabled = !!value;
		return 0;
	case WAIT_IRQ:
	case EFUSE:
		return -EOPNOTSUPP;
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

static int vpu_mmap(struct file *f, struct vm_area_struct *area)
{
	struct region *r;
	int rc;

	if (!(area->vm_flags & VM_SHARED) || (area->vm_flags & VM_EXEC))
		return -EINVAL;
	vm_flags_clear(area, VM_MAYEXEC);
	guard(mutex)(&lock);
	list_for_each_entry(r, &regions, node) {
		if (area->vm_pgoff != r->desc.offset >> PAGE_SHIFT ||
		    (r->owner && r->owner != f) ||
		    area->vm_end - area->vm_start != PAGE_ALIGN(r->desc.size))
			continue;
		rc = remap_vmalloc_range(area, r->mem, 0);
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

	if (len != sizeof(fw))
		return -EINVAL;
	if (copy_from_user(&fw, buf, len))
		return -EFAULT;
	if (fw.size != len || fw.core || fw.reg_offset)
		return -EINVAL;
	guard(mutex)(&lock);
	staged = fw;
	WRITE_ONCE(firmware_bytes, len);
	return len;
}

static int vpu_open(struct inode *inode, struct file *f)
{
	struct region *r;

	guard(mutex)(&lock);
	if (!users) {
		r = reserve(NULL, REGS, SZ_16K);
		if (IS_ERR(r))
			return PTR_ERR(r);
	}
	users++;
	return 0;
}

static int vpu_release(struct inode *inode, struct file *f)
{
	struct region *r, *next;
	unsigned int i;

	guard(mutex)(&lock);
	users--;
	for (i = 0; i < ARRAY_SIZE(contexts); i++)
		if (contexts[i] == f)
			contexts[i] = NULL;
	list_for_each_entry_safe(r, next, &regions, node)
		if (!users || r->owner == f)
			detach(r);
	if (!users) {
		next_token = SZ_1M;
		memzero_explicit(&staged, sizeof(staged));
		WRITE_ONCE(firmware_bytes, 0);
		clock_enabled = false;
	}
	return 0;
}

static const struct file_operations vpu_ops = {
	.owner = THIS_MODULE, .open = vpu_open, .release = vpu_release,
	.mmap = vpu_mmap, .unlocked_ioctl = vpu_ioctl, .write = vpu_write,
};
static struct miscdevice vpu_dev = {
	.minor = MISC_DYNAMIC_MINOR, .name = "vpu", .fops = &vpu_ops, .mode = 0600,
};

static int __init vpu_init(void)
{
	static_assert(sizeof(struct firmware) == 0x40c);
	if (!vm || !of_machine_is_compatible("arm,vexpress,v2p-ca9"))
		return -ENODEV;
	return misc_register(&vpu_dev);
}

static void __exit vpu_exit(void)
{
	misc_deregister(&vpu_dev);
}

module_init(vpu_init);
module_exit(vpu_exit);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("Gerda VDI buffer and PM record ABI for VExpress");
