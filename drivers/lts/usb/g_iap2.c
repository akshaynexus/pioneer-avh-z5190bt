// SPDX-License-Identifier: GPL-2.0-only
/* AVH 8.11 legacy sampling parameters, now backed by the kernel UAC2 function. */
#include <linux/module.h>
#include <linux/usb/audio-v2.h>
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
	/* 8.11 clock 5 has two discrete RANGE entries. Clock 6 has one.
	 * Keep the requested initial rate first for u_audio's ALSA card.
	 */
	if (c_srate == 44100 || c_srate == 48000)
		audio->c_srates[1] = c_srate == 44100 ? 48000 : 44100;
	audio->p_chmask = p_chmask;
	audio->c_chmask = c_chmask;
	audio->p_ssize = p_ssize;
	audio->c_ssize = c_ssize;
	audio->p_hs_bint = audio->c_hs_bint = 4;
	audio->p_mute_present = audio->p_volume_present = false;
	audio->c_mute_present = audio->c_volume_present = false;
	audio->c_sync = USB_ENDPOINT_SYNC_ADAPTIVE;
	audio->p_terminal_type = 0x0300;
	audio->c_terminal_type = 0x0200;
	snprintf(audio->clksrc_in_name, sizeof(audio->clksrc_in_name), "%uHz", p_srate);
	snprintf(audio->clksrc_out_name, sizeof(audio->clksrc_out_name), "%uHz", c_srate);
	return 0;
}

/* The stock descriptor lists stop after the OUT stream, even though
 * both ALSA directions and clock sources are present. Keep the third
 * interface's zero-bandwidth alternate so its allocated number is valid.
 * Only edit the function's private copies from usb_assign_descriptors.
 */
static void legacy_descriptors(struct usb_descriptor_header **list)
{
	struct usb_descriptor_header **active = NULL;

	for (; list && *list; ++list) {
		struct usb_descriptor_header *h = *list;

		if (h->bDescriptorType == USB_DT_INTERFACE) {
			struct usb_interface_descriptor *iface = (void *)h;

			active = iface->bAlternateSetting == 1 ? list : NULL;
		} else if (h->bDescriptorType == USB_DT_CS_INTERFACE &&
			   h->bLength == sizeof(struct uac_clock_source_descriptor)) {
			struct uac_clock_source_descriptor *clk = (void *)h;

			if (clk->bDescriptorSubtype == UAC2_CLOCK_SOURCE)
				clk->bmControls = 0x07; /* frequency R/W, validity R */
		} else if (h->bDescriptorType == USB_DT_ENDPOINT && active) {
			struct usb_endpoint_descriptor *ep = (void *)h;

			if (usb_endpoint_dir_in(ep) && c_chmask) {
				*active = NULL;
				break;
			}
			/* f_uac2 adds one extra frame for Windows. The AVH
			 * endpoint fits exactly 48 stereo S16_LE frames/ms.
			 */
			if (usb_endpoint_dir_out(ep) && c_ssize == 2 && c_chmask == 3 &&
			    (c_srate == 44100 || c_srate == 48000))
				ep->wMaxPacketSize = cpu_to_le16(192);
		}
	}
}

#define COMPANION_DESCRIPTORS legacy_descriptors
#define COMPANION "uac2"
#include "avh_composite.h"
