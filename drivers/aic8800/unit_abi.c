/*
 * Compile-time check that this tree lays structures out like the receiver's
 * own 3.14.19 kernel. The stock kernel has no IKCONFIG and no modversions, so
 * insmod accepts a module with the wrong layout and it corrupts memory later.
 *
 * Each number was read from the named function in the stock 8.11 kernel, not
 * from these headers. Do not adjust one to make the build pass.
 */
#include <linux/module.h>
#include <linux/kthread.h>
#include <linux/netdevice.h>
#include <linux/sched.h>
#include <linux/skbuff.h>
#include <linux/slab.h>
#include <linux/usb.h>
#include <linux/usb/hcd.h>
#include <net/cfg80211.h>
#include <net/sock.h>

#define AT(type, field, offset) BUILD_BUG_ON(offsetof(type, field) != (offset))

static int __init unit_abi_init(void)
{
	/* usb_control_msg, usb_get_status: smallest pool is 128 bytes. Slots
	 * below it are NULL, so a constant kmalloc(64) would fault. */
	BUILD_BUG_ON(KMALLOC_MIN_SIZE != 128);
	/* __alloc_skb, __netdev_alloc_skb */
	BUILD_BUG_ON(SMP_CACHE_BYTES != 64);

	AT(struct usb_device, dev, 104);		/* usb_set_interface */
	AT(struct usb_device, descriptor, 316);		/* usb_reset_device */
	AT(struct usb_device, bos, 336);		/* usb_reset_device */
	AT(struct usb_device, actconfig, 344);		/* usb_ifnum_to_if */
	AT(struct usb_interface, dev, 32);		/* usb_set_interface */
	AT(struct usb_hcd, bandwidth_mutex, 256);	/* usb_set_interface */

	AT(struct task_struct, exit_code, 408);		/* kthread_stop */
	AT(struct task_struct, vfork_done, 536);	/* kthread_should_stop */
	AT(struct task_struct, sighand, 716);		/* allow_signal */

	AT(struct sk_buff, sk, 16);			/* sock_rfree */
	AT(struct sk_buff, cb, 24);			/* skb_complete_wifi_ack */
	AT(struct sk_buff, len, 80);			/* __pskb_pull_tail */
	AT(struct sk_buff, data_len, 84);		/* __pskb_pull_tail */
	AT(struct sk_buff, tail, 148);			/* __pskb_pull_tail */
	AT(struct sk_buff, end, 152);			/* __pskb_pull_tail */
	AT(struct sk_buff, data, 160);			/* __pskb_pull_tail */
	AT(struct sk_buff, truesize, 164);		/* sock_rfree */

	AT(struct net_device, netdev_ops, 264);		/* dev_get_stats */
	AT(struct net_device, ieee80211_ptr, 424);	/* cfg80211_disconnected */
	AT(struct net_device, nd_net, 616);		/* dev_change_net_namespace */
	AT(struct net_device, dev, 632);		/* dev_change_net_namespace */
	AT(struct net_device_ops, ndo_get_stats64, 60);	/* dev_get_stats */
	AT(struct net_device_ops, ndo_get_phys_port_id, 172); /* dev_get_phys_port_id */
	AT(struct wiphy, bands, 160);			/* __ieee80211_get_channel */

	AT(struct sock, sk_rmem_alloc, 124);		/* sock_rfree */
	AT(struct sock, sk_flags, 180);			/* sk_clear_memalloc */
	AT(struct sock, sk_allocation, 232);		/* sk_clear_memalloc */
	return -ENODEV;
}
module_init(unit_abi_init);
MODULE_LICENSE("GPL");
