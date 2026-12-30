// SPDX-License-Identifier: GPL-2.0-only
/* iAP control packets plus a CDC-NCM interface for the stock USB manager. */
#include <linux/module.h>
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

#define COMPANION "ncm"
#include "avh_composite.h"
