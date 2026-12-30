// SPDX-License-Identifier: GPL-2.0-only
/* AVH 8.11 legacy sampling parameters, now backed by the kernel UAC2 function. */
#include <linux/module.h>
#include "u_uac2.h"

static unsigned int p_chmask = 3, c_chmask = 3, p_ssize = 2, c_ssize = 2;
static unsigned int p_srate = 44100, c_srate = 44100;

module_param(p_chmask, uint, 0444);
module_param(c_chmask, uint, 0444);
module_param(p_ssize, uint, 0444);
module_param(c_ssize, uint, 0444);
module_param(p_srate, uint, 0444);
module_param(c_srate, uint, 0444);

static int configure_companion(struct usb_function_instance *fi)
{
	struct f_uac2_opts *audio = container_of(fi, struct f_uac2_opts, func_inst);

	if (!p_srate || !c_srate || p_srate > 192000 || c_srate > 192000 ||
	    p_ssize < 1 || p_ssize > 4 || c_ssize < 1 || c_ssize > 4 ||
	    !(p_chmask | c_chmask))
		return -EINVAL;

	audio->p_srates[0] = p_srate;
	audio->c_srates[0] = c_srate;
	audio->p_chmask = p_chmask;
	audio->c_chmask = c_chmask;
	audio->p_ssize = p_ssize;
	audio->c_ssize = c_ssize;
	audio->p_hs_bint = audio->c_hs_bint = 4;
	audio->p_mute_present = audio->p_volume_present = false;
	audio->c_mute_present = audio->c_volume_present = false;
	audio->c_sync = USB_ENDPOINT_SYNC_ADAPTIVE;
	return 0;
}

#define COMPANION "uac2"
#include "avh_composite.h"
