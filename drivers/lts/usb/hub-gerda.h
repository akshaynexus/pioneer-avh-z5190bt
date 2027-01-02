/* SPDX-License-Identifier: GPL-2.0-only */
/* Included once by hub.c. The 8.11 kernel adds these root hub files and
 * funcmng uses them for port power, status and short-circuit reports:
 *   port_ctrl    "%x %x %x": value, hub feature, port (write only)
 *   port_status  hub line, then one "port status" line for each port
 *   oc_ind       reads and removes the oldest over-current record
 * Stock also has port_reset. No 8.11 program or library refers to it.
 */
#include <linux/of.h>

#define GERDA_OC_RECORDS	16

struct gerda_oc {
	struct usb_bus *bus;
	char name[16];
	int port;
	u32 status;
};

static DEFINE_SPINLOCK(gerda_oc_lock);
static struct gerda_oc gerda_oc[GERDA_OC_RECORDS];
static unsigned int gerda_oc_count;

static bool gerda_hub(const struct usb_device *hdev)
{
	return of_machine_is_compatible("panasonic,gerdac-hwe");
}

static void gerda_oc_drop(unsigned int i)
{
	memmove(&gerda_oc[i], &gerda_oc[i + 1],
		(--gerda_oc_count - i) * sizeof(gerda_oc[0]));
}

/* usb_notify_oc. A port keeps its first record until userspace reads it. */
static void gerda_oc_note(struct usb_device *hdev, int port, u32 status)
{
	struct gerda_oc *oc;
	unsigned int i;

	guard(spinlock_irqsave)(&gerda_oc_lock);
	for (i = 0; i < gerda_oc_count; i++)
		if (gerda_oc[i].bus == hdev->bus && gerda_oc[i].port == port &&
		    !strcmp(gerda_oc[i].name, dev_name(&hdev->dev)))
			return;
	if (gerda_oc_count == GERDA_OC_RECORDS)
		gerda_oc_drop(0);
	oc = &gerda_oc[gerda_oc_count++];
	oc->bus = hdev->bus;
	oc->port = port;
	oc->status = status;
	strscpy(oc->name, dev_name(&hdev->dev));
}

static void gerda_oc_forget(struct usb_device *hdev)
{
	unsigned int i = 0;

	if (hdev->parent)
		return;
	guard(spinlock_irqsave)(&gerda_oc_lock);
	while (i < gerda_oc_count) {
		if (gerda_oc[i].bus == hdev->bus)
			gerda_oc_drop(i);
		else
			i++;
	}
}

/* Upstream restores power after the cool-down. 8.11 leaves the port off
 * until funcmng has seen the record, so a shorted cable stays unpowered.
 */
static bool gerda_port_overcurrent(struct usb_hub *hub, int port, u16 status, u16 change)
{
	if (!gerda_hub(hub->hdev))
		return false;
	usb_hub_set_port_power(hub->hdev, hub, port, false);
	gerda_oc_note(hub->hdev, port, status | change << 16);
	return true;
}

static ssize_t port_ctrl_store(struct device *dev, struct device_attribute *attr,
			       const char *buf, size_t count)
{
	struct usb_device *hdev = to_usb_device(dev);
	unsigned int value, feature, port;
	struct usb_hub *hub;
	int ret;

	if (sscanf(buf, "%x %x %x", &value, &feature, &port) != 3 || !port)
		return -EINVAL;
	ret = usb_lock_device_interruptible(hdev);
	if (ret)
		return -EINTR;
	hub = usb_hub_to_struct_hub(hdev);
	/* A test mode passes its selector in the high byte of the port. */
	if (!hub || !(port & 0xff) || (port & 0xff) > hdev->maxchild) {
		ret = -EINVAL;
		goto out;
	}
	ret = usb_autoresume_device(hdev);
	if (ret)
		goto out;
	if (feature == USB_PORT_FEAT_POWER)
		ret = usb_hub_set_port_power(hdev, hub, port, value);
	else if (value)
		ret = set_port_feature(hdev, port, feature);
	else
		ret = usb_clear_port_feature(hdev, port, feature);
	/* Let the hub work disconnect a device that just lost power. */
	if (!ret && !value && feature == USB_PORT_FEAT_POWER) {
		set_bit(port, hub->change_bits);
		kick_hub_wq(hub);
	}
	usb_autosuspend_device(hdev);
out:
	usb_unlock_device(hdev);
	return ret < 0 ? -EINVAL : count;
}
static DEVICE_ATTR_WO(port_ctrl);

static ssize_t port_status_show(struct device *dev, struct device_attribute *attr,
				char *buf)
{
	struct usb_device *hdev = to_usb_device(dev);
	u16 status, change;
	struct usb_hub *hub;
	ssize_t len = -EINVAL;
	int port;

	if (usb_lock_device_interruptible(hdev))
		return -EINTR;
	hub = usb_hub_to_struct_hub(hdev);
	if (!hub || usb_autoresume_device(hdev))
		goto out;
	if (hub_hub_status(hub, &status, &change))
		goto idle;
	len = sysfs_emit(buf, "%u %08X\n", 0, status || change);
	for (port = 1; port <= hdev->maxchild; port++) {
		if (usb_hub_port_status(hub, port, &status, &change)) {
			len = -EINVAL;
			goto idle;
		}
		len += sysfs_emit_at(buf, len, "%u %08X\n", port, status);
	}
idle:
	usb_autosuspend_device(hdev);
out:
	usb_unlock_device(hdev);
	return len;
}
static DEVICE_ATTR_RO(port_status);

static ssize_t oc_ind_show(struct device *dev, struct device_attribute *attr, char *buf)
{
	struct usb_device *hdev = to_usb_device(dev);
	unsigned int i;
	ssize_t len;

	guard(spinlock_irqsave)(&gerda_oc_lock);
	for (i = 0; i < gerda_oc_count; i++) {
		if (gerda_oc[i].bus != hdev->bus)
			continue;
		len = sysfs_emit(buf, "%s %d %08x\n", gerda_oc[i].name,
				 gerda_oc[i].port, gerda_oc[i].status);
		gerda_oc_drop(i);
		return len;
	}
	return 0;
}
static DEVICE_ATTR_RO(oc_ind);

static struct attribute *gerda_hub_attrs[] = {
	&dev_attr_port_ctrl.attr,
	&dev_attr_port_status.attr,
	&dev_attr_oc_ind.attr,
	NULL,
};

static umode_t gerda_hub_visible(struct kobject *kobj, struct attribute *attr, int n)
{
	struct usb_device *hdev = to_usb_device(kobj_to_dev(kobj));

	return !hdev->parent && gerda_hub(hdev) ? attr->mode : 0;
}

const struct attribute_group gerda_hub_attr_grp = {
	.attrs = gerda_hub_attrs,
	.is_visible = gerda_hub_visible,
};
