/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef AVH_GERDA_CONTROLS_H
#define AVH_GERDA_CONTROLS_H
#include <linux/spinlock_types.h>
#include <linux/types.h>

int gerda_usb_get(unsigned int port);
void gerda_usb_put(unsigned int port);
int gerda_host_get(void);
void gerda_host_put(void);
void gerda_host_pins(unsigned int port);
int gerda_vpu_clock_get(void);
void gerda_vpu_clock_put(void);
u32 gerda_vpu_clock_set(bool enabled);

/* GPIO words are shared by gpiolib and the EHCI port pins. The PHY words are
 * shared by the two device ports and the EHCI power sequence.
 */
extern raw_spinlock_t gerda_pin_lock;
extern spinlock_t gerda_phy_lock;
#endif
