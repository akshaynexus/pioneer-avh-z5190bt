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
	atomic_t maps;
	struct file *transaction;
	bool attached;
};

static DEFINE_MUTEX(block_lock);
static struct block blocks[MAX_BLOCKS];
static unsigned int total_bytes;

static void release_block(struct block *b)
{
	total_bytes -= b->bytes;
	vfree(b->data);
	*b = (struct block){};
}

static int allocate(struct isc_memory *m, void __user *arg)
{
	struct block *b;
	unsigned int i;

	if (!m->bytes || !PAGE_ALIGNED(m->bytes))
		return -EINVAL;
	if (m->bytes > MAX_BYTES - total_bytes)
		return -ENOMEM;
	for (i = 0; i < MAX_BLOCKS; i++)
		if (!blocks[i].data)
			break;
	if (i == MAX_BLOCKS)
		return -ENOMEM;
	b = &blocks[i];
	b->data = vmalloc_user(m->bytes);
	if (!b->data)
		return -ENOMEM;
	b->bytes = m->bytes;
	total_bytes += m->bytes;
	m->block = i + 1;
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
	if (!m->block || m->block > MAX_BLOCKS)
		return -EINVAL;
	b = &blocks[m->block - 1];
	if (!b->data || m->bytes != b->bytes)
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

	if (!vma->vm_pgoff || vma->vm_pgoff > MAX_BLOCKS ||
	    !(vma->vm_flags & VM_SHARED) || (vma->vm_flags & VM_EXEC))
		return -EINVAL;
	mutex_lock(&block_lock);
	b = &blocks[vma->vm_pgoff - 1];
	if (b->transaction == file && !b->attached && !atomic_read(&b->maps) &&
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
