/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef AVH_VPU_TEST_H
#define AVH_VPU_TEST_H

/* ARM EABI. Both probes link directly to the receiver's VDI and libc. */
typedef unsigned int u32;
typedef unsigned short u16;
struct buffer {
	u32 size, offset, cookie;
	unsigned char *user;
};

extern int vdi_init(u32), vdi_release(u32);
extern int vdi_open_instance(u32, u32), vdi_close_instance(u32, u32);
extern int vdi_get_instance_num(u32);
extern int vdi_allocate_dma_memory(u32, struct buffer *);
extern void vdi_free_dma_memory(u32, struct buffer *);
extern int vdi_get_common_memory(u32, struct buffer *);
extern int vdi_write_register(u32, u32, u32);
extern u32 vdi_read_register(u32, u32);
extern int VPU_WaitInterrupt(u32, int);
extern void VPU_ClearInterrupt(u32);
extern int open(const char *, int, ...), close(int), ioctl(int, u32, ...);
extern int write(int, const void *, u32), read(int, void *, u32);
extern int *__errno_location(void);
extern int fork(void), waitpid(int, int *, int), usleep(u32);
extern void _exit(int) __attribute__((noreturn));
extern void *mmap(void *, u32, int, int, int, u32);
extern int munmap(void *, u32);

#define STR1(x) #x
#define STR(x) STR1(x)
#define SAY(s) write(1, s "\n", sizeof(s))
#define CHECK(c) do { if (!(c)) { SAY("VPU FAIL " __FILE_NAME__ ":" STR(__LINE__) " " #c); _exit(1); } } while (0)

enum { STATUS = 0x10, CLEAR = 0x0c, REASON = 0x174 };

void trigger(void);
void check_staged(void);
void check_decoder(void);

#endif
