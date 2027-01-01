/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef GERDA_SERIAL_VM_H
#define GERDA_SERIAL_VM_H

#include <linux/irq.h>
#include <linux/workqueue.h>

/* Serial register callbacks run under the port lock. Deliver simulated
 * interrupts from workqueue context so the real handler can take it.
 */
struct gerda_serial_irq {
	struct work_struct work;
	int number;
};

int gerda_serial_vm_irq(struct device *dev, struct gerda_serial_irq *line);

static inline void gerda_serial_raise(struct gerda_serial_irq *line)
{
	schedule_work(&line->work);
}

/* Match the hardware ID and trigger, independent of Linux IRQ numbering. */
static inline int gerda_serial_check_irq(int irq, unsigned int id, unsigned int type)
{
	struct irq_data *data;

	if (irq < 0)
		return irq;
	data = irq_get_irq_data(irq);
	if (!data || irqd_to_hwirq(data) != id || irqd_get_trigger_type(data) != type)
		return -EINVAL;
	return irq;
}

#endif
