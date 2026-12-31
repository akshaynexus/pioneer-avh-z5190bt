/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef AVH_IAP2_H
#define AVH_IAP2_H

#include <linux/usb/composite.h>

/* A profile chooses its file ABI before usb_get_function(). Configfs
 * instances keep conventional Linux readiness semantics.
 */
struct avh_iap2_opts {
	struct usb_function_instance instance;
	bool legacy_poll;
};

static inline struct avh_iap2_opts *iap2_opts(struct usb_function_instance *fi)
{
	return container_of(fi, struct avh_iap2_opts, instance);
}

#endif
