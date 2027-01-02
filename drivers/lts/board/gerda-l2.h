/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef GERDA_L2_H
#define GERDA_L2_H
#include <linux/init.h>
#ifdef CONFIG_AVH_GERDA_DMA_ALIGN
void __init gerda_l2_map_io(void);
#else
static inline void gerda_l2_map_io(void) { }
#endif
#endif
