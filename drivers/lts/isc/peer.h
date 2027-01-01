/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef GERDA_PEER_H
#define GERDA_PEER_H

#include <linux/interrupt.h>
#include <linux/io.h>
#include <linux/wait.h>

#define ISC_BELLS 5

/* ARM little-endian, shared by the two Gerda CPUs. The controller sets the
 * capacity and offsets, the writer publishes tail and the reader head. */
struct ring {
	u8 cpu, state;
	u16 capacity, head, tail;
	u32 memory_base;
	u8 data[];
};

struct isc_control {
	u16 signature;
	u8 count, reserved;
	u32 bytes;
	u8 lock[4];
	u16 offset[2];
};

struct isc_notice {
	wait_queue_head_t wait;
	atomic_t count;
	int irq;
};

struct isc_link {
	struct isc_control *control;
	struct ring *tx, *rx;
	u16 tx_bytes, rx_bytes;
	void __iomem *notify;
	u32 control_base, bell_base;
	struct isc_notice notice[ISC_BELLS];
	unsigned int registered;
	bool loopback;
	u32 vm_send, vm_ack;
	atomic_t vm_retries;
};

int isc_link_open(struct isc_link *link, bool vm);
void isc_link_close(struct isc_link *link);
int isc_shared_lock(u8 *lock, u8 mask);
void isc_shared_unlock(u8 *lock, u8 mask);
int isc_memory_init(struct isc_link *link);
int isc_tx_lock(struct isc_link *link);
void isc_tx_finish(struct isc_link *link, unsigned int notification);

#endif
