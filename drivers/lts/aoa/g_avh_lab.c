// SPDX-License-Identifier: GPL-2.0-only
// A synthetic Android endpoint. Bind only to dummy_hcd on VExpress.
#include <linux/delay.h>
#include <linux/module.h>
#include <linux/of.h>
#include <linux/usb/composite.h>
#include <linux/workqueue.h>

static struct usb_function_instance *instance;
static struct usb_function *loop;
static unsigned int step;
static unsigned short product = 0x2d00;
static unsigned short protocol;
static bool legacy_hid_index;
static bool passed;
module_param(passed, bool, 0444);
module_param(product, ushort, 0444);
module_param(protocol, ushort, 0444);
module_param(legacy_hid_index, bool, 0444);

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
	.bNumConfigurations = 1,
};

/* An optional pre-accessory device checks each host request before
 * disconnecting and re-enumerating with the accessory product ID.
 */
static const char * const identification[] = {
	"AVH lab", "Virtual receiver", "USB transport test",
	"1.0", "https://example.invalid/avh", "lab-0",
};
static struct usb_composite_dev *active;
static unsigned int phase;
static bool accessory;

static void switch_mode(struct work_struct *work)
{
	if (usb_gadget_disconnect(active->gadget))
		return;
	msleep(150);
	active->desc.idVendor = cpu_to_le16(0x18d1);
	active->desc.idProduct = cpu_to_le16(product);
	WRITE_ONCE(accessory, true);
	usb_gadget_connect(active->gadget);
}
static DECLARE_DELAYED_WORK(switch_work, switch_mode);

static void check_handshake(struct usb_ep *ep, struct usb_request *req)
{
	if (req->status || req->actual != req->length)
		return;
	if (phase >= 1 && phase <= ARRAY_SIZE(identification) &&
	    memcmp(req->buf, identification[phase - 1], req->length))
		return;
	if (++phase == ARRAY_SIZE(identification) + 2)
		schedule_delayed_work(&switch_work, msecs_to_jiffies(30));
}

static int handshake(struct usb_configuration *c, const struct usb_ctrlrequest *ctrl)
{
	struct usb_request *req = c->cdev->req;
	unsigned int index = le16_to_cpu(ctrl->wIndex);
	unsigned int len = le16_to_cpu(ctrl->wLength);

	if (ctrl->wValue)
		return -EOPNOTSUPP;
	if (!phase) {
		if (ctrl->bRequestType != 0xc0 || ctrl->bRequest != 51 || len != 2 || index)
			return -EOPNOTSUPP;
		((u8 *)req->buf)[0] = protocol;
		((u8 *)req->buf)[1] = 0;
	} else if (phase <= ARRAY_SIZE(identification)) {
		if (ctrl->bRequestType != 0x40 || ctrl->bRequest != 52 ||
		    index != phase - 1 || len != strlen(identification[index]) + 1)
			return -EOPNOTSUPP;
	} else if (phase != ARRAY_SIZE(identification) + 1 ||
		   ctrl->bRequestType != 0x40 || ctrl->bRequest != 53 || index || len) {
		return -EOPNOTSUPP;
	}
	req->length = len;
	req->zero = 0;
	req->complete = check_handshake;
	return usb_ep_queue(c->cdev->gadget->ep0, req, GFP_ATOMIC);
}

/* Check a short descriptor tail, an exact two-packet descriptor, a
 * 16-bit report ID and a burst at the host's eight-report limit.
 */
static const struct {
	u16 id;
	u8 request, index, length;
} expected[] = {
	{17, 54, 141, 0}, {17, 56, 0, 64}, {17, 56, 64, 64},
	{17, 56, 128, 13}, {17, 57, 0, 7}, {17, 55, 0, 0},
	{0x8a11, 54, 128, 0}, {0x8a11, 56, 0, 64}, {0x8a11, 56, 64, 64},
	{0x8a11, 57, 0, 1}, {0x8a11, 57, 0, 63}, {0x8a11, 57, 0, 64},
	{0x8a11, 57, 0, 65}, {0x8a11, 57, 0, 127}, {0x8a11, 57, 0, 128},
	{0x8a11, 57, 0, 129}, {0x8a11, 57, 0, 255}, {0x8a11, 55, 0, 0},
};

static void check_data(struct usb_ep *ep, struct usb_request *req)
{
	unsigned int i, offset;
	u8 *buf = req->buf;

	if (step >= ARRAY_SIZE(expected) || req->status || req->actual != req->length)
		return;
	offset = expected[step].request == 56 ? expected[step].index : 0;
	for (i = 0; i < req->actual; i++)
		if (buf[i] != (u8)(i + offset))
			return;
	if (++step == ARRAY_SIZE(expected))
		WRITE_ONCE(passed, true);
}

/* Private loopback test request. Use a real stalled dummy endpoint so
 * recovery must clear the halt on the correct pipe before the next URB.
 */
static int halt_bulk(struct usb_composite_dev *dev, u16 direction)
{
	struct usb_ep *ep;

	if (direction != USB_DIR_IN && direction != USB_DIR_OUT)
		return -EINVAL;
	gadget_for_each_ep(ep, dev->gadget) {
		int rc;

		if (!ep->enabled || !ep->desc || !usb_endpoint_xfer_bulk(ep->desc) ||
		    (ep->desc->bEndpointAddress & USB_DIR_IN) != direction)
			continue;
		rc = usb_ep_set_halt(ep);
		if (rc)
			return rc;
		dev->req->length = 0;
		dev->req->zero = 0;
		return usb_ep_queue(dev->gadget->ep0, dev->req, GFP_ATOMIC);
	}
	return -ENODEV;
}

static int setup(struct usb_configuration *c, const struct usb_ctrlrequest *ctrl)
{
	struct usb_request *req = c->cdev->req;
	unsigned int index;

	if (!READ_ONCE(accessory))
		return handshake(c, ctrl);
	if (!protocol && ctrl->bRequestType == 0x40 && ctrl->bRequest == 0x7e &&
	    !ctrl->wValue && !ctrl->wLength)
		return halt_bulk(c->cdev, le16_to_cpu(ctrl->wIndex));
	if (protocol == 1 || step >= ARRAY_SIZE(expected))
		return -EOPNOTSUPP;
	index = expected[step].index;
	if (legacy_hid_index && expected[step].request == 56)
		index /= 64;
	if (ctrl->bRequestType != 0x40 ||
	    ctrl->bRequest != expected[step].request ||
	    le16_to_cpu(ctrl->wValue) != expected[step].id ||
	    le16_to_cpu(ctrl->wIndex) != index ||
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
	cancel_delayed_work_sync(&switch_work);
	active = NULL;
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
	if (product != 0x2d00 && product != 0x2d01 &&
	    product != 0x2d04 && product != 0x2d05)
		return -EINVAL;
	if (protocol > 2)
		return -EINVAL;
	device.idVendor = cpu_to_le16(protocol ? 0xfffe : 0x18d1);
	device.idProduct = cpu_to_le16(protocol ? 1 : product);
	rc = usb_string_ids_tab(dev, names);
	if (rc < 0)
		return rc;
	device.iManufacturer = names[USB_GADGET_MANUFACTURER_IDX].id;
	device.iProduct = names[USB_GADGET_PRODUCT_IDX].id;
	instance = usb_get_function_instance("Loopback");
	if (IS_ERR(instance))
		return PTR_ERR(instance);
	active = dev;
	phase = 0;
	accessory = !protocol;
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
