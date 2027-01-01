// SPDX-License-Identifier: GPL-2.0-only
/* iAP control packets plus a CDC-NCM interface for the stock USB manager. */
#include <linux/module.h>
#include <linux/unaligned.h>
#include <linux/usb/cdc.h>
#include "u_ether.h"
#include "u_ncm.h"

USB_ETHERNET_MODULE_PARAMETERS();

static int configure_companion(struct usb_function_instance *fi)
{
	struct f_ncm_opts *ncm = container_of(fi, struct f_ncm_opts, func_inst);

	gether_set_qmult(ncm->net, qmult);
	if (dev_addr && gether_set_dev_addr(ncm->net, dev_addr))
		return -EINVAL;
	if (host_addr && gether_set_host_addr(ncm->net, host_addr))
		return -EINVAL;
	return 0;
}

/* 8.11 usb_f_ncm.ko .data+0x00. Its input-size setter accepts
 * [2048, dwNtbInMaxSize], a single size. Keep the Linux NCM framing,
 * packet filter, notification, format and CRC implementations.
 */
#define AVH_NTB_IN 2048
#define AVH_NTB_OUT 3072
static const struct usb_cdc_ncm_ntb_parameters avh_ntb = {
	.wLength = cpu_to_le16(sizeof(avh_ntb)),
	.bmNtbFormatsSupported = cpu_to_le16(3),
	.dwNtbInMaxSize = cpu_to_le32(AVH_NTB_IN),
	.wNdpInDivisor = cpu_to_le16(4),
	.wNdpInAlignment = cpu_to_le16(4),
	.dwNtbOutMaxSize = cpu_to_le32(AVH_NTB_OUT),
	.wNdpOutDivisor = cpu_to_le16(4),
	.wNdpOutAlignment = cpu_to_le16(4),
};

static int (*ncm_setup)(struct usb_function *, const struct usb_ctrlrequest *);
static int (*ncm_alt)(struct usb_function *, unsigned int, unsigned int);

static void input_size_complete(struct usb_ep *ep, struct usb_request *req)
{
	if (!req->status && (req->actual != 4 || get_unaligned_le32(req->buf) != AVH_NTB_IN))
		usb_ep_set_halt(ep);
}

static int legacy_setup(struct usb_function *f, const struct usb_ctrlrequest *ctrl)
{
	struct usb_composite_dev *cdev = f->config->cdev;
	struct usb_request *req = cdev->req;
	unsigned int len = le16_to_cpu(ctrl->wLength);

	/* Interface 0 is iAP. NCM control and data are 1 and 2. */
	switch ((ctrl->bRequestType << 8) | ctrl->bRequest) {
	case 0xa180: /* GET_NTB_PARAMETERS, .text+0xa28 */
		if (!len || ctrl->wValue || le16_to_cpu(ctrl->wIndex) != 1)
			return -EOPNOTSUPP;
		len = min_t(unsigned int, len, sizeof(avh_ntb));
		memcpy(req->buf, &avh_ntb, len);
		break;
	case 0xa185: /* GET_NTB_INPUT_SIZE, +0x9e4 */
		if (len < 4 || ctrl->wValue || le16_to_cpu(ctrl->wIndex) != 1)
			return -EOPNOTSUPP;
		len = 4;
		put_unaligned_le32(AVH_NTB_IN, req->buf);
		break;
	case 0x2186: /* SET_NTB_INPUT_SIZE, +0x9a4 and +0x74c */
		if (len != 4 || ctrl->wValue || le16_to_cpu(ctrl->wIndex) != 1)
			return -EOPNOTSUPP;
		req->complete = input_size_complete;
		break;
	default:
		return ncm_setup(f, ctrl);
	}
	req->zero = 0;
	req->length = len;
	return usb_ep_queue(cdev->gadget->ep0, req, GFP_ATOMIC);
}

static void ntb_limits(struct usb_function *f)
{
	struct gether *port = container_of(f, struct gether, func);

	port->fixed_in_len = AVH_NTB_IN;
	port->fixed_out_len = AVH_NTB_OUT;
}

static int legacy_alt(struct usb_function *f, unsigned int intf, unsigned int alt)
{
	int rc;

	/* Reselecting the active data alt resets f_ncm's limits and can
	 * immediately submit RX requests for a running netdev. Disconnect
	 * first so the next gether_connect() queues 3072-byte buffers.
	 * Otherwise a full legacy NTB waits forever for a short packet.
	 */
	if (intf == 2 && alt == 1 && f->get_alt(f, intf) == 1) {
		rc = ncm_alt(f, intf, 0);
		if (rc)
			return rc;
		ntb_limits(f);
	}
	rc = ncm_alt(f, intf, alt);
	if (!rc)
		ntb_limits(f);
	return rc;
}

static void legacy_ncm_descriptors(struct usb_descriptor_header **list, bool high);

static void legacy_ncm(struct usb_function *f)
{
	/* This legacy composite owns one instance. Configfs is independent. */
	ntb_limits(f);
	ncm_setup = f->setup;
	ncm_alt = f->set_alt;
	f->setup = legacy_setup;
	f->set_alt = legacy_alt;
	legacy_ncm_descriptors(f->fs_descriptors, false);
	legacy_ncm_descriptors(f->hs_descriptors, true);
}

static void legacy_ncm_descriptors(struct usb_descriptor_header **list, bool high)
{
	for (; list && *list; list++) {
		struct usb_descriptor_header *h = *list;
		u8 *d = (u8 *)h;

		if (h->bDescriptorType == USB_DT_ENDPOINT) {
			struct usb_endpoint_descriptor *ep = (void *)h;

			if (usb_endpoint_xfer_int(ep)) {
				ep->wMaxPacketSize = cpu_to_le16(16);
				ep->bInterval = high ? 9 : 32;
			}
		} else if (h->bDescriptorType == USB_DT_CS_INTERFACE) {
			if (h->bLength == 5 && d[2] == USB_CDC_HEADER_TYPE)
				put_unaligned_le16(0x0110, d + 3);
			if (h->bLength == 6 && d[2] == USB_CDC_NCM_TYPE)
				d[5] = 0x11;
			if (h->bLength == 13 && d[2] == USB_CDC_ETHERNET_TYPE)
				put_unaligned_le16(1514, d + 8);
		}
	}
}

#define COMPANION_BOUND legacy_ncm
#define COMPANION "ncm"
#include "avh_composite.h"
