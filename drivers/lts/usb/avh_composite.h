/* SPDX-License-Identifier: GPL-2.0-only */
/* Shared legacy module entry points for the two mutually exclusive profiles.
 * COMPANION selects a Linux gadget function. Linux's composite layer handles
 * the stock USB descriptor override parameters supplied by funcmng.
 */
#include <linux/usb/composite.h>
#include "avh_iap2.h"

USB_GADGET_COMPOSITE_OPTIONS();

static struct usb_device_descriptor avh_device = {
	.bLength = USB_DT_DEVICE_SIZE,
	.bDescriptorType = USB_DT_DEVICE,
	.bcdUSB = cpu_to_le16(0x0200),
	.idVendor = cpu_to_le16(0x0525),
	.idProduct = cpu_to_le16(0xa4a1),
	.bNumConfigurations = 1,
};

static struct usb_string avh_names[] = {
	[USB_GADGET_MANUFACTURER_IDX].s = "Panasonic Corporation",
	[USB_GADGET_PRODUCT_IDX].s = "DVD Reciever", /* 8.11 default spelling */
	[USB_GADGET_SERIAL_IDX].s = "10",
	{},
};
static struct usb_gadget_strings avh_language = {
	.language = 0x409,
	.strings = avh_names,
};
static struct usb_gadget_strings *avh_strings[] = { &avh_language, NULL };

static struct usb_configuration avh_config = {
	.label = "iAP2",
	.bConfigurationValue = 1,
	.bmAttributes = USB_CONFIG_ATT_SELFPOWER,
};

static const char * const function_names[] = { "iap2", COMPANION };
static struct usb_function_instance *instances[ARRAY_SIZE(function_names)];
static struct usb_function *functions[ARRAY_SIZE(function_names)];

static int avh_unbind(struct usb_composite_dev *cdev)
{
	int i;

	for (i = ARRAY_SIZE(function_names) - 1; i >= 0; --i) {
		if (!IS_ERR_OR_NULL(functions[i]))
			usb_put_function(functions[i]);
		if (!IS_ERR_OR_NULL(instances[i]))
			usb_put_function_instance(instances[i]);
		functions[i] = NULL;
		instances[i] = NULL;
	}
	return 0;
}

static int avh_add_functions(struct usb_configuration *config)
{
	int i, rc;

	for (i = 0; i < ARRAY_SIZE(function_names); ++i) {
		functions[i] = usb_get_function(instances[i]);
		if (IS_ERR(functions[i]))
			return PTR_ERR(functions[i]);
		rc = usb_add_function(config, functions[i]);
		if (rc)
			return rc;
	}
#ifdef COMPANION_BOUND
	COMPANION_BOUND(functions[1]);
#endif
#ifdef COMPANION_DESCRIPTORS
	COMPANION_DESCRIPTORS(functions[1]->fs_descriptors);
	COMPANION_DESCRIPTORS(functions[1]->hs_descriptors);
#endif
	return 0;
}

static int avh_bind(struct usb_composite_dev *cdev)
{
	int i, rc;

	for (i = 0; i < ARRAY_SIZE(function_names); ++i) {
		instances[i] = usb_get_function_instance(function_names[i]);
		if (IS_ERR(instances[i])) {
			rc = PTR_ERR(instances[i]);
			goto fail;
		}
	}
	iap2_opts(instances[0])->legacy_profile = true;
	rc = configure_companion(instances[1]);
	if (rc)
		goto fail;
	rc = usb_string_ids_tab(cdev, avh_names);
	if (rc)
		goto fail;
	avh_device.iManufacturer = avh_names[USB_GADGET_MANUFACTURER_IDX].id;
	avh_device.iProduct = avh_names[USB_GADGET_PRODUCT_IDX].id;
	avh_device.iSerialNumber = avh_names[USB_GADGET_SERIAL_IDX].id;
	rc = usb_add_config(cdev, &avh_config, avh_add_functions);
	if (rc)
		goto fail;
	usb_composite_overwrite_options(cdev, &coverwrite);
	return 0;
fail:
	avh_unbind(cdev);
	return rc;
}

static struct usb_composite_driver avh_driver = {
	.name = KBUILD_MODNAME,
	.dev = &avh_device,
	.strings = avh_strings,
	.max_speed = USB_SPEED_HIGH,
	.bind = avh_bind,
	.unbind = avh_unbind,
};

module_usb_composite_driver(avh_driver);
MODULE_DESCRIPTION("AVH USB iAP + " COMPANION " composite");
MODULE_SOFTDEP("pre: usb_f_iap2 usb_f_" COMPANION);
MODULE_LICENSE("GPL");
