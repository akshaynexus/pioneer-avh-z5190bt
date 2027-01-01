/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef AVH_GERDA_CONTROLS_H
#define AVH_GERDA_CONTROLS_H
#include <linux/types.h>

int gerda_usb_get(unsigned int port);
void gerda_usb_put(unsigned int port);
int gerda_vpu_clock_get(void);
void gerda_vpu_clock_put(void);
u32 gerda_vpu_clock_set(bool enabled);
#endif
