// SPDX-License-Identifier: GPL-2.0-only
// ARM libisc.so opens a new fd on each operation. A transaction spans the
// pre/post ioctls and mmap or munmap, while a block may outlive that fd.
#include <linux/capability.h>
#include <linux/mm.h>
#include <linux/mutex.h>
#include <linux/pagemap.h>
#include <linux/uaccess.h>
#include <linux/vmalloc.h>
#include "gerda-memory.h"
#include "isc.h"
#include "peer.h"
#include "table.h"

#define VM_BYTES (16U << 20)
#define MAX_BLOCKS 128
#define ISC_POOL_BASE 0xa2000000U

/* Internal table operations. Neither is accepted as a user ioctl. */
enum { TABLE_CHECK, TABLE_LAST_UNMAP };

struct block {
	void *data;
	u32 bytes;
	u16 page;
	bool attached, imported;
	atomic_t maps;
	struct file *transaction;
	struct block *next;
};

static DEFINE_MUTEX(block_lock);
static struct block blocks[MAX_BLOCKS];
static struct isc_table table;
static struct isc_link *link;
static void *snapshot, *shared;
static u32 pool_bytes, metadata_bytes;

/* memblock_init uses control+4 for the metadata prefix length.
 * isc_attach_mem takes the CPU's base from FIFO+8. Require
 * agreement with a single independent full-pool reservation before mapping
 * even the header. No physical table is ever initialized by this driver.
 */
static int map_table(struct device_node *np, struct isc_link *l)
{
	struct device_node *mem __free(device_node) = of_parse_phandle(np, "memory-region", 0);
	struct resource res;
	u32 bytes;
	int rc;

	if (!mem || of_address_to_resource(mem, 0, &res) ||
	    resource_size(&res) > ((u32)U16_MAX << PAGE_SHIFT))
		return -EINVAL;
	bytes = resource_size(&res);
	metadata_bytes = READ_ONCE(l->control->bytes);
	if (!PAGE_ALIGNED(bytes) || !metadata_bytes || !PAGE_ALIGNED(metadata_bytes) ||
	    metadata_bytes >= bytes || isc_table_bytes(bytes >> PAGE_SHIFT) > metadata_bytes ||
	    READ_ONCE(l->rx->memory_base) != ISC_POOL_BASE)
		return -EINVAL;
	rc = gerda_reserved_window(np, ISC_POOL_BASE, bytes, &res);
	if (rc)
		return rc;
	if (!request_mem_region(ISC_POOL_BASE, bytes, "gerda-isc-pool"))
		return -EBUSY;
	pool_bytes = bytes;
	shared = memremap(ISC_POOL_BASE, metadata_bytes, MEMREMAP_WC);
	return shared ? 0 : -ENOMEM;
}

/* block_lock serializes local transactions. The second shared lock byte
 * protects the peer table. Never fault on a user pointer or allocate while
 * holding it. No link read from the peer indexes live shared memory.
 */
static int update_table(struct block *b, unsigned int cmd)
{
	u8 *lock = &link->control->lock[1];
	unsigned int bytes = isc_table_bytes(table.pages);
	int rc = -EINVAL;

	if (isc_shared_lock(lock, BIT(0)))
		return -EBUSY;
	if (shared) {
		u16 *header = snapshot;

		memcpy(snapshot, shared, bytes);
		if (READ_ONCE(link->control->bytes) != metadata_bytes ||
		    READ_ONCE(link->rx->memory_base) != ISC_POOL_BASE ||
		    header[0] != PAGE_SHIFT || header[1] != table.pages)
			goto unlock;
	}
	/* A physical peer can change any link between calls. Validate every
	 * snapshot. Only the private VM table has no external writer, so it
	 * can retain the run heads built at init and maintained on split and
	 * merge. Both paths validate each requested ID, span and hold.
	 */
	rc = shared || cmd == TABLE_CHECK ? isc_table_check(&table) : 0;
	if (rc)
		goto unlock;
	if (cmd == TABLE_CHECK) {
		/* A physical mmap must still have the pending attach that
		 * authorized it. An initial validation has no local block.
		 */
		if (b && (!table.heads[b->page] || !isc_bit(table.used, b->page) ||
			  isc_span(&table, b->page) != b->bytes >> PAGE_SHIFT ||
			  !isc_bit(table.pending[1], b->page) ||
			  isc_bit(table.attached[1], b->page)))
			rc = -EINVAL;
		goto unlock;
	}
	if (cmd == ISC_ALLOC) {
		b->page = isc_table_alloc(&table, b->bytes >> PAGE_SHIFT);
		if (!b->page)
			rc = -ENOMEM;
	} else if (cmd == TABLE_LAST_UNMAP) {
		/* An exiting process cannot issue the detach pair. Validate
		 * both steps in one snapshot under the same peer lock.
		 */
		rc = isc_table_op(&table, ISC_DETACH, b->page, b->bytes >> PAGE_SHIFT);
		cmd = ISC_DETACH_POST;
		if (!rc)
			rc = isc_table_op(&table, cmd, b->page, b->bytes >> PAGE_SHIFT);
	} else {
		rc = isc_table_op(&table, cmd, b->page, b->bytes >> PAGE_SHIFT);
	}
	if (!rc && shared)
		isc_table_publish(&table, shared, cmd, b->page);
unlock:
	isc_shared_unlock(lock, BIT(0));
	return rc;
}

int isc_memory_init(struct isc_link *l)
{
	unsigned int pages = 1 + (VM_BYTES >> PAGE_SHIFT), first = 1;
	int rc;

	static_assert(PAGE_SHIFT == 12);
	if (!l->loopback) {
		struct device_node *np __free(device_node) =
			of_find_compatible_node(NULL, NULL, "panasonic,gerda-isc-memory");

		if (!np || !of_device_is_available(np))
			return 0; /* message transport only */
		rc = map_table(np, l);
		if (rc)
			return rc;
		pages = pool_bytes >> PAGE_SHIFT;
		first = metadata_bytes >> PAGE_SHIFT;
	}
	link = l;
	snapshot = vzalloc(isc_table_bytes(pages));
	table.heads = vzalloc(pages);
	if (!snapshot || !table.heads)
		return -ENOMEM;
	isc_table_bind(&table, snapshot, table.heads, pages, first);
	if (l->loopback)
		isc_mark_run(&table, first, pages - first, false);
	return update_table(NULL, TABLE_CHECK);
}

static struct block *find_block(unsigned long page)
{
	unsigned int i;

	for (i = 0; i < MAX_BLOCKS; i++)
		if (blocks[i].page == page)
			return &blocks[i];
	return NULL;
}

static void discard(struct block *b)
{
	vfree(b->data);
	*b = (struct block){};
}

static int allocate(struct isc_memory *m, void __user *arg)
{
	struct block *b = find_block(0);
	int rc;

	if (!m->bytes || !PAGE_ALIGNED(m->bytes))
		return -EINVAL;
	if (!b || m->bytes > (table.pages - table.first) << PAGE_SHIFT)
		return -ENOMEM;
	if (!shared) {
		b->data = vmalloc_user(m->bytes);
		if (!b->data)
			return -ENOMEM;
	}
	b->bytes = m->bytes;
	rc = update_table(b, ISC_ALLOC);
	if (rc) {
		discard(b);
		return rc;
	}
	m->block = b->page;
	if (copy_to_user_nofault(arg, m, sizeof(*m))) {
		if (!update_table(b, ISC_FREE))
			discard(b);
		return -EFAULT;
	}
	return 0;
}

/* libisc opens /dev/isc even for each short message. Track only unfinished
 * PREs on the file, so a message close never waits behind a map or scans
 * other clients' allocations. block_lock protects the file's chain.
 */
static void track(struct block *b, struct file *file)
{
	b->transaction = file;
	b->next = file->private_data;
	file->private_data = b;
}

static void untrack(struct block *b)
{
	struct file *file = b->transaction;
	struct block *head = file->private_data;

	if (head == b) {
		file->private_data = b->next;
	} else {
		/* A direct ioctl client can POST several PREs out of order. */
		while (head->next != b)
			head = head->next;
		head->next = b->next;
	}
	b->transaction = NULL;
	b->next = NULL;
}

static int finish(struct block *b, unsigned int cmd)
{
	int rc = update_table(b, cmd);

	if (!rc) {
		b->attached = cmd == ISC_ATTACH_POST;
		untrack(b);
		if (b->imported && !b->attached)
			discard(b);
	}
	return rc;
}

static int memory_op(struct file *file, unsigned int cmd,
		     struct isc_memory *m, void __user *arg)
{
	struct block *b;
	int rc;

	if (cmd == ISC_ALLOC)
		return allocate(m, arg);
	if (!m->block || !m->bytes || m->bytes > (table.pages - table.first) << PAGE_SHIFT)
		return -EINVAL;
	b = find_block(m->block);
	if (!b && cmd == ISC_ATTACH && shared) {
		/* The controller can allocate a block first. Only import a
		 * verified run for attachment. Never free a peer allocation.
		 */
		b = find_block(0);
		if (!b)
			return -ENOMEM;
		b->page = m->block;
		b->bytes = PAGE_ALIGN(m->bytes);
		b->imported = true;
	}
	if (!b)
		return -EINVAL;
	/* 8.11 isc_free_mem +0x118c checks holds before memblock_free
	 * compares lengths. ATTACH and DETACH check lengths first.
	 */
	if (cmd == ISC_FREE && (b->transaction || b->attached || atomic_read(&b->maps)))
		return -EBUSY;
	if (PAGE_ALIGN(m->bytes) != b->bytes)
		return -EINVAL;

	switch (cmd) {
	case ISC_FREE:
		if (b->imported)
			return -EINVAL;
		rc = update_table(b, cmd);
		if (!rc)
			discard(b);
		return rc;
	case ISC_ATTACH:
		if (b->transaction || b->attached || atomic_read(&b->maps))
			return -EBUSY;
		rc = update_table(b, cmd);
		if (rc) {
			if (b->imported)
				discard(b);
			return rc;
		}
		track(b, file);
		m->offset = (shared ? ISC_POOL_BASE : 0) + ((u32)b->page << PAGE_SHIFT);
		if (copy_to_user_nofault(arg, m, sizeof(*m))) {
			finish(b, ISC_DETACH_POST);
			return -EFAULT;
		}
		return 0;
	case ISC_DETACH:
		if (b->transaction || !b->attached)
			return -EINVAL;
		rc = update_table(b, cmd);
		if (!rc)
			track(b, file);
		return rc;
	case ISC_ATTACH_POST:
	case ISC_DETACH_POST:
		/* The opposite POST cancels a failed mmap or munmap. */
		if (b->transaction != file)
			return -EINVAL;
		if ((cmd == ISC_ATTACH_POST) != !!atomic_read(&b->maps))
			return -EBUSY;
		return finish(b, cmd);
	default:
		return -ENOTTY;
	}
}

long isc_memory_ioctl(struct file *file, unsigned int cmd, void __user *arg)
{
	struct isc_memory m;

	if (!link)
		return -ENODEV;
	if (shared && !capable(CAP_SYS_RAWIO))
		return -EPERM;
	if (cmd < ISC_ALLOC || cmd > ISC_DETACH_POST)
		return -ENOTTY;
	if (copy_from_user(&m, arg, sizeof(m)))
		return -EFAULT;
	/* mmap and VMA teardown take block_lock with mmap_lock held. Resolve
	 * any write faults (including fork COW) before taking block_lock,
	 * then use nofault copies with rollback if the mapping changes.
	 */
	if ((cmd == ISC_ALLOC || cmd == ISC_ATTACH) &&
	    fault_in_safe_writeable(arg, sizeof(m)))
		return -EFAULT;
	guard(mutex)(&block_lock);
	return memory_op(file, cmd, &m, arg);
}

static void map_open(struct vm_area_struct *vma)
{
	struct block *b = vma->vm_private_data;

	atomic_inc(&b->maps);
}

static void map_close(struct vm_area_struct *vma)
{
	struct block *b = vma->vm_private_data;

	guard(mutex)(&block_lock);
	if (!atomic_dec_and_test(&b->maps) || b->transaction || !b->attached)
		return;
	/* A normal libisc detach already has a PRE on a different fd.
	 * Recover only a lost mapping after a committed attach. Never free
	 * the allocation or clear a peer bit on process exit.
	 */
	if (!update_table(b, TABLE_LAST_UNMAP)) {
		b->attached = false;
		if (b->imported)
			discard(b);
	}
}

static const struct vm_operations_struct map_ops = {
	.open = map_open,
	.close = map_close,
};

int isc_map(struct file *file, struct vm_area_struct *vma)
{
	unsigned long base = shared ? ISC_POOL_BASE >> PAGE_SHIFT : 0;
	struct block *b;
	int rc;

	if (!link || !(vma->vm_flags & VM_SHARED) || (vma->vm_flags & VM_EXEC) ||
	    vma->vm_pgoff < base + table.first || vma->vm_pgoff >= base + table.pages)
		return -EINVAL;
	if (shared && !capable(CAP_SYS_RAWIO))
		return -EPERM;
	guard(mutex)(&block_lock);
	b = find_block(vma->vm_pgoff - base);
	if (!b || b->transaction != file || b->attached || atomic_read(&b->maps) ||
	    vma->vm_end - vma->vm_start != b->bytes ||
	    b->bytes > (table.pages - b->page) << PAGE_SHIFT)
		return -EINVAL;
	vm_flags_clear(vma, VM_MAYEXEC);
	vm_flags_set(vma, VM_DONTCOPY | VM_DONTDUMP | VM_DONTEXPAND);
	if (shared) {
		rc = update_table(b, TABLE_CHECK);
		if (rc)
			return rc;
		vm_flags_set(vma, VM_IO);
		vma->vm_page_prot = pgprot_writecombine(vma->vm_page_prot);
		rc = io_remap_pfn_range(vma, vma->vm_start, base + b->page,
					b->bytes, vma->vm_page_prot);
	} else {
		rc = remap_vmalloc_range(vma, b->data, 0);
	}
	if (!rc) {
		vma->vm_private_data = b;
		vma->vm_ops = &map_ops;
		map_open(vma);
	}
	return rc;
}

int isc_close(struct inode *inode, struct file *file)
{
	/* Last file reference. No ioctl can add another transaction. */
	if (!file->private_data)
		return 0;

	guard(mutex)(&block_lock);
	while (file->private_data) {
		struct block *b = file->private_data;

		/* Leave the shared busy bit intact on peer failure, but drop
		 * the local reference to the closing file even on error.
		 */
		if (finish(b, atomic_read(&b->maps) ? ISC_ATTACH_POST : ISC_DETACH_POST))
			untrack(b);
	}
	return 0;
}

void isc_memory_exit(void)
{
	unsigned int i;

	/* Outstanding controller allocations do not belong to module exit. */
	for (i = 0; i < MAX_BLOCKS; i++)
		discard(&blocks[i]);
	vfree(snapshot);
	vfree(table.heads);
	if (shared)
		memunmap(shared);
	if (pool_bytes)
		release_mem_region(ISC_POOL_BASE, pool_bytes);
}
