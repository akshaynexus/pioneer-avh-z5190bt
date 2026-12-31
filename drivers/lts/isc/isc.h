/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef GERDA_ISC_H
#define GERDA_ISC_H

#include <linux/fs.h>
#include <linux/ioctl.h>
#include <linux/types.h>

/* ARM EABI. libisc.so opens a fresh fd on every call, including detach. */
struct isc_tx {
	u32 destination, route, address, length;
};

struct isc_rx {
	u32 route, address, capacity;
};

struct isc_memory {
	u16 block, reserved;
	u32 bytes, offset, address;
};

#define ISC_WRITE       _IOWR(0x5c, 0x01, struct isc_tx)
#define ISC_READ        _IOWR(0x5c, 0x02, struct isc_rx)
#define ISC_ALLOC       _IOWR(0x5c, 0x11, struct isc_memory)
#define ISC_FREE        _IOWR(0x5c, 0x12, struct isc_memory)
#define ISC_ATTACH      _IOWR(0x5c, 0x13, struct isc_memory)
#define ISC_DETACH      _IOWR(0x5c, 0x14, struct isc_memory)
#define ISC_ATTACH_POST _IOWR(0x5c, 0x15, struct isc_memory)
#define ISC_DETACH_POST _IOWR(0x5c, 0x16, struct isc_memory)

bool isc_is_loopback(void);
int isc_send(unsigned int dest, unsigned int route, const void *buf, unsigned int length);
int isc_receive(unsigned int route, void *buf, unsigned int length);
long isc_memory_ioctl(struct file *file, unsigned int cmd, void __user *arg);
int isc_map(struct file *file, struct vm_area_struct *vma);
int isc_close(struct inode *inode, struct file *file);
void isc_memory_exit(void);

#endif
