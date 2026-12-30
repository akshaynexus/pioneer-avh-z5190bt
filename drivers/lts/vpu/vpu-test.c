// SPDX-License-Identifier: GPL-2.0-only
// Link directly to the stock ARM VDI library in the initramfs.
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
extern int vdi_set_bit_firmware_to_pm(u32, const u16 *);
extern int open(const char *, int, ...), close(int), ioctl(int, u32, ...);
extern int write(int, const void *, u32), read(int, void *, u32);
extern void _exit(int) __attribute__((noreturn));
extern void *mmap(void *, u32, int, int, int, u32);
extern int munmap(void *, u32);

#define STR1(x) #x
#define STR(x) STR1(x)
#define SAY(s) write(1, s "\n", sizeof(s))
#define CHECK(c) do { if (!(c)) { SAY("VPU FAIL line " STR(__LINE__) " " #c); _exit(1); } } while (0)

static u16 words[512];

void _start(void)
{
	struct buffer a = { .size = 8193 }, b = { .size = 4096 }, common = {0};
	struct buffer other = {0};
	int fd, param;
	char text[8];
	unsigned char *map;

	CHECK(vdi_init(0) == 0);
	CHECK(vdi_get_instance_num(0) == 0);
	CHECK(vdi_get_common_memory(0, &common) == 0);
	CHECK(common.user && common.size == 2552064 && common.offset);
	for (u32 i = 0; i < 4; i++) {
		CHECK(vdi_open_instance(0, i) == 0);
		CHECK(vdi_get_instance_num(0) == (int)i + 1);
	}
	CHECK(vdi_allocate_dma_memory(0, &a) == 0);
	CHECK(vdi_allocate_dma_memory(0, &b) == 0);
	CHECK(a.size == 8193 && b.size == 4096 && a.user && b.user);
	CHECK(a.offset && a.cookie && a.offset != b.offset && b.offset != common.offset);
	for (u32 i = 0; i < a.size; i++)
		a.user[i] = (unsigned char)(i * 13 + 3);
	for (u32 i = 0; i < b.size; i++)
		b.user[i] = (unsigned char)(i * 7);
	for (u32 i = 0; i < a.size; i++)
		CHECK(a.user[i] == (unsigned char)(i * 13 + 3));
	for (u32 i = 0; i < b.size; i++)
		CHECK(b.user[i] == (unsigned char)(i * 7));

	fd = open("/dev/vpu", 2);
	CHECK(fd >= 0);
	other.size = common.size;
	CHECK(ioctl(fd, 0x5606, &other) == 0);
	CHECK(other.offset == common.offset);
	map = mmap(0, other.size, 3, 1, fd, other.offset);
	CHECK(map != (void *)-1);
	common.user[16] = 0xc3;
	CHECK(map[16] == 0xc3);
	CHECK(munmap(map, other.size) == 0);
	CHECK(mmap(0, a.size, 3, 1, fd, a.offset) == (void *)-1);
	CHECK(ioctl(fd, 0x5601, &a) == -1);
	/* The original library frees before munmap. A retired handle must not
	 * support new mappings, while existing VMAs retain their pages. */
	other.size = 4096;
	CHECK(ioctl(fd, 0x5600, &other) == 0);
	map = mmap(0, other.size, 3, 1, fd, other.offset);
	CHECK(map != (void *)-1);
	map[0] = 0x5a;
	CHECK(ioctl(fd, 0x5601, &other) == 0);
	CHECK(mmap(0, other.size, 3, 1, fd, other.offset) == (void *)-1);
	CHECK(map[0] == 0x5a);
	CHECK(munmap(map, other.size) == 0);
	CHECK(write(fd, words, sizeof(words)) == -1);
	CHECK(close(fd) == 0);

	for (u32 i = 0; i < 512; i++)
		words[i] = (u16)(i * 37);
	CHECK(vdi_set_bit_firmware_to_pm(0, words) == 0);
	param = open("/sys/module/vpu/parameters/firmware_bytes", 0);
	CHECK(param >= 0 && read(param, text, sizeof(text)) == 5);
	CHECK(text[0] == '1' && text[1] == '0' && text[2] == '3' && text[3] == '6');
	CHECK(close(param) == 0);
	vdi_free_dma_memory(0, &a);
	vdi_free_dma_memory(0, &b);
	for (int i = 3; i >= 0; i--) {
		CHECK(vdi_close_instance(0, i) == 0);
		CHECK(vdi_get_instance_num(0) == i);
	}
	CHECK(vdi_release(0) == 0);
	param = open("/sys/module/vpu/parameters/firmware_bytes", 0);
	CHECK(param >= 0 && read(param, text, sizeof(text)) == 2 && text[0] == '0');
	CHECK(close(param) == 0);
	SAY("AVH-VPU-PASS");
	_exit(0);
}
