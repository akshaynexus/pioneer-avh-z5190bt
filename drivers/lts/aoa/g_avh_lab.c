// SPDX-License-Identifier: GPL-2.0-only
// A synthetic Android endpoint. Bind only to dummy_hcd on VExpress.
#include <linux/module.h>
#include <linux/of.h>
#include <linux/usb/composite.h>

static struct usb_function_instance *instance;
static struct usb_function *loop;
static unsigned int step;
static bool passed;
module_param(passed, bool, 0444);

static struct usb_string names[] = {
	[USB_GADGET_MANUFACTURER_IDX].s = "AVH lab",
	[USB_GADGET_PRODUCT_IDX].s = "Accessory fixture",
	{},
};
static struct usb_gadget_strings english = { .language = 0x409, .strings = names };
static struct usb_gadget_strings *languages[] = { &english, NULL };

static struct usb_device_descriptor device = {
	.bLength = sizeof(device),
	.bDescriptorType = USB_DT_DEVICE,
	.bcdUSB = cpu_to_le16(0x0200),
	.idVendor = cpu_to_le16(0x18d1),
	.idProduct = cpu_to_le16(0x2d00),
	.bNumConfigurations = 1,
};

static void check_data(struct usb_ep *ep, struct usb_request *req)
{
	unsigned int i;
	u8 *buf = req->buf;

	if (req->status || req->actual != req->length)
		return;
	for (i = 0; i < req->actual; i++)
		if (buf[i] != (u8)(i + (step == 2 ? 64 : 0)))
			return;
	if (++step == 5)
		WRITE_ONCE(passed, true);
}

static int setup(struct usb_configuration *c, const struct usb_ctrlrequest *ctrl)
{
	static const struct {
		u8 request, index, length;
	} expected[] = {
		{54, 77, 0}, {56, 0, 64}, {56, 64, 13}, {57, 0, 7}, {55, 0, 0},
	};
	struct usb_request *req = c->cdev->req;

	if (step >= ARRAY_SIZE(expected) || ctrl->bRequestType != 0x40 ||
	    ctrl->bRequest != expected[step].request || le16_to_cpu(ctrl->wValue) != 17 ||
	    le16_to_cpu(ctrl->wIndex) != expected[step].index ||
	    le16_to_cpu(ctrl->wLength) != expected[step].length)
		return -EOPNOTSUPP;
	req->length = expected[step].length;
	req->zero = 0;
	req->complete = check_data;
	return usb_ep_queue(c->cdev->gadget->ep0, req, GFP_ATOMIC);
}

static struct usb_configuration config = {
	.label = "Accessory fixture", .bConfigurationValue = 1, .bmAttributes = USB_CONFIG_ATT_ONE,
	.setup = setup,
};

static int functions(struct usb_configuration *c)
{
	int rc;

	loop = usb_get_function(instance);
	if (IS_ERR(loop))
		return PTR_ERR(loop);
	rc = usb_add_function(c, loop);
	if (rc)
		return rc;
	/* Per-instance copies from usb_assign_descriptors. */
	((struct usb_interface_descriptor *)loop->fs_descriptors[0])->bInterfaceSubClass = 0xff;
	((struct usb_interface_descriptor *)loop->hs_descriptors[0])->bInterfaceSubClass = 0xff;
	return 0;
}

static int unbind(struct usb_composite_dev *dev)
{
	if (!IS_ERR_OR_NULL(loop))
		usb_put_function(loop);
	if (!IS_ERR_OR_NULL(instance))
		usb_put_function_instance(instance);
	loop = NULL;
	instance = NULL;
	return 0;
}

static int bind(struct usb_composite_dev *dev)
{
	int rc;

	if (!of_machine_is_compatible("arm,vexpress,v2p-ca9") ||
	    strcmp(dev->gadget->name, "dummy_udc"))
		return -ENODEV;
	rc = usb_string_ids_tab(dev, names);
	if (rc < 0)
		return rc;
	device.iManufacturer = names[USB_GADGET_MANUFACTURER_IDX].id;
	device.iProduct = names[USB_GADGET_PRODUCT_IDX].id;
	instance = usb_get_function_instance("Loopback");
	if (IS_ERR(instance))
		return PTR_ERR(instance);
	step = 0;
	passed = false;
	rc = usb_add_config(dev, &config, functions);
	if (rc)
		unbind(dev);
	return rc;
}

static struct usb_composite_driver fixture = {
	.name = "g_avh_lab", .dev = &device, .strings = languages,
	.max_speed = USB_SPEED_HIGH,
	.bind = bind, .unbind = unbind,
};
module_usb_composite_driver(fixture);
MODULE_DESCRIPTION("VExpress Android accessory test endpoint");
MODULE_LICENSE("GPL");
