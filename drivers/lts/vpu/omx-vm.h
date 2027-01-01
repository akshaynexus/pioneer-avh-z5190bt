// SPDX-License-Identifier: GPL-2.0-only
#ifndef AVH_OMX_VM_H
#define AVH_OMX_VM_H

#include "vpu-test.h"

extern int open64(const char *, int, ...), setenv(const char *, const char *, int);
extern int strcmp(const char *, const char *), memcmp(const void *, const void *, u32);
extern void *memcpy(void *, const void *, u32);
enum { BUSY = 0x160, COMMAND = 0x164 };

void omx_vm_init(void);
void omx_boot_start(void);
void omx_boot_check(void);
void omx_vm_release(void);
const unsigned char *omx_ring(u32 start, u32 bytes);

#endif
