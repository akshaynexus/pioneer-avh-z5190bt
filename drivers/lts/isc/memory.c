// SPDX-License-Identifier: GPL-2.0-only
// ARM libisc.so uses a two-phase attach/detach around mmap/munmap. No
// file-local identity is required across separate library calls.
#include <linux/mm.h>
#include <linux/mutex.h>
#include <linux/uaccess.h>
#include <linux/vmalloc.h>
#include "isc.h"

#define MAX_BYTES (16U << 20)
#define MAX_BLOCKS 128

struct block {
	void *data;
	u32 bytes;
	u16 page;
	atomic_t maps;
	struct file *transaction;
	bool attached;
};

static DEFINE_MUTEX(block_lock);
static struct block blocks[MAX_BLOCKS];

/* Stock block IDs are page indices, independent of the descriptor slot.
 * The VM uses page 1 for its first token. The backing pages are private
 * vmalloc allocations and never derived from the token as physical memory.
 * At most N+1 gaps exist between N active blocks.
 */
struct extent {
	u16 page, count;
};

static struct extent gaps[MAX_BLOCKS + 1] = { { 1, MAX_BYTES >> PAGE_SHIFT } };
static unsigned int ngaps = 1;

static struct block *find_block(unsigned long page)
{
	unsigned int i;

	for (i = 0; i < MAX_BLOCKS; i++)
		if (blocks[i].page == page && blocks[i].data)
			return &blocks[i];
	return NULL;
}

static struct extent take_gap(unsigned int i)
{
	struct extent gap = gaps[i];

	ngaps--;
	if (i < ngaps)
		memmove(&gaps[i], &gaps[i + 1], (ngaps - i) * sizeof(gap));
	return gap;
}

/* memblock_add_free_block inserts before equal-size extents. This tie
 * break makes the latest free available first. All calls hold block_lock.
 */
static void add_gap(struct extent gap)
{
	unsigned int i;

	for (i = 0; i < ngaps && gaps[i].count < gap.count; i++)
		;
	if (i < ngaps)
		memmove(&gaps[i + 1], &gaps[i], (ngaps - i) * sizeof(gap));
	gaps[i] = gap;
	ngaps++;
}

static u16 reserve_pages(unsigned int count)
{
	struct extent gap;
	unsigned int i;

	for (i = 0; i < ngaps; i++) {
		if (gaps[i].count < count)
			continue;
		gap = take_gap(i);
		if (gap.count > count)
			add_gap((struct extent){ gap.page + count, gap.count - count });
		return gap.page;
	}
	return 0;
}

static void release_block(struct block *b)
{
	struct extent gap = { b->page, b->bytes >> PAGE_SHIFT };
	unsigned int i = 0;

	while (i < ngaps) {
		if (gaps[i].page + gaps[i].count == gap.page)
			gap.page = gaps[i].page;
		else if (gap.page + gap.count != gaps[i].page) {
			i++;
			continue;
		}
		gap.count += take_gap(i).count;
	}
	add_gap(gap);
	vfree(b->data);
	*b = (struct block){};
}

static int allocate(struct isc_memory *m, void __user *arg)
{
	struct block *b;
	unsigned int i;

	if (!m->bytes || !PAGE_ALIGNED(m->bytes))
		return -EINVAL;
	if (m->bytes > MAX_BYTES)
		return -ENOMEM;
	for (i = 0; i < MAX_BLOCKS; i++)
		if (!blocks[i].data)
			break;
	if (i == MAX_BLOCKS)
		return -ENOMEM;
	b = &blocks[i];
	b->page = reserve_pages(m->bytes >> PAGE_SHIFT);
	if (!b->page)
		return -ENOMEM;
	b->bytes = m->bytes;
	b->data = vmalloc_user(m->bytes);
	if (!b->data) {
		release_block(b);
		return -ENOMEM;
	}
	m->block = b->page;
	if (copy_to_user(arg, m, sizeof(*m))) {
		release_block(b);
		return -EFAULT;
	}
	return 0;
}

static int memory_op(struct file *file, unsigned int cmd,
		     struct isc_memory *m, void __user *arg)
{
	struct block *b;

	if (cmd == ISC_ALLOC)
		return allocate(m, arg);
	b = find_block(m->block);
	/* memblock_check (+0x17ac) rounds a peer's payload length up to
	 * whole pages. Require the same allocation start and page count.
	 */
	if (!b || !m->bytes || m->bytes > b->bytes || PAGE_ALIGN(m->bytes) != b->bytes)
		return -EINVAL;

	switch (cmd) {
	case ISC_FREE:
		if (b->transaction || b->attached || atomic_read(&b->maps))
			return -EBUSY;
		release_block(b);
		break;
	case ISC_ATTACH:
		if (b->transaction || b->attached || atomic_read(&b->maps))
			return -EBUSY;
		/* A guest token, never a PFN supplied by a client. */
		m->offset = (u32)m->block << PAGE_SHIFT;
		if (copy_to_user(arg, m, sizeof(*m)))
			return -EFAULT;
		b->transaction = file;
		break;
	case ISC_DETACH:
		if (b->transaction || !b->attached)
			return -EINVAL;
		b->transaction = file;
		break;
	case ISC_ATTACH_POST:
	case ISC_DETACH_POST:
		/* Stock also uses the opposite POST to undo a failed mapping. */
		if (b->transaction != file)
			return -EINVAL;
		if ((cmd == ISC_ATTACH_POST) != !!atomic_read(&b->maps))
			return -EBUSY;
		b->attached = cmd == ISC_ATTACH_POST;
		b->transaction = NULL;
		break;
	default:
		return -ENOTTY;
	}
	return 0;
}

long isc_memory_ioctl(struct file *file, unsigned int cmd, void __user *arg)
{
	struct isc_memory m;
	int rc;

	if (cmd < ISC_ALLOC || cmd > ISC_DETACH_POST)
		return -ENOTTY;
	if (copy_from_user(&m, arg, sizeof(m)))
		return -EFAULT;
	mutex_lock(&block_lock);
	rc = memory_op(file, cmd, &m, arg);
	mutex_unlock(&block_lock);
	return rc;
}

static void map_open(struct vm_area_struct *vma)
{
	struct block *b = vma->vm_private_data;

	atomic_inc(&b->maps);
}

static void map_close(struct vm_area_struct *vma)
{
	struct block *b = vma->vm_private_data;

	atomic_dec(&b->maps);
}

static const struct vm_operations_struct map_ops = {
	.open = map_open,
	.close = map_close,
};

int isc_map(struct file *file, struct vm_area_struct *vma)
{
	struct block *b;
	int rc = -EINVAL;

	if (!(vma->vm_flags & VM_SHARED) || (vma->vm_flags & VM_EXEC))
		return -EINVAL;
	mutex_lock(&block_lock);
	b = find_block(vma->vm_pgoff);
	if (b && b->transaction == file && !b->attached && !atomic_read(&b->maps) &&
	    vma->vm_end - vma->vm_start == b->bytes) {
		vm_flags_clear(vma, VM_MAYEXEC);
		vm_flags_set(vma, VM_DONTCOPY | VM_DONTDUMP | VM_DONTEXPAND);
		rc = remap_vmalloc_range(vma, b->data, 0);
		if (!rc) {
			vma->vm_private_data = b;
			vma->vm_ops = &map_ops;
			map_open(vma);
		}
	}
	mutex_unlock(&block_lock);
	return rc;
}

int isc_close(struct inode *inode, struct file *file)
{
	int i;

	mutex_lock(&block_lock);
	for (i = 0; i < MAX_BLOCKS; i++)
		if (blocks[i].transaction == file)
			blocks[i].transaction = NULL;
	mutex_unlock(&block_lock);
	return 0;
}

void isc_memory_exit(void)
{
	int i;

	for (i = 0; i < MAX_BLOCKS; i++)
		if (blocks[i].data)
			release_block(&blocks[i]);
}
