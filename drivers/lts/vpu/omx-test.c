// SPDX-License-Identifier: GPL-2.0-only
/* Run the 8.11 Bellagio and AVC component in an isolated ARM VM process. */
#include "vpu-test.h"
#include "avc-sample.h"

extern int open64(const char *, int, ...), setenv(const char *, const char *, int);
extern int strcmp(const char *, const char *), memcmp(const void *, const void *, u32);
extern void *memcpy(void *, const void *, u32), *g_malloc(u32);
extern void *mmap64(void *, u32, int, int, int, long long);
extern int mprotect(void *, u32, int), mincore(void *, u32, unsigned char *);
extern u32 alarm(u32), _G_VpuDecInfo[24];

enum {
	BOARD_SIZE = 56 << 20, BOARD_BASE = 0xa2800000, PAGE = 4096,
	RUN = 0x00, PC = 0x18, BUSY = 0x160, COMMAND = 0x164,
	CODE = 0x100, WORK = 0x104, PARAM = 0x108,
};

static int vm, board_fd = -1, vpu_fd = -1;
static unsigned char *arena;

/* The constructor always asks for a board mapping. Only these two symbols
 * are exported by this executable. No physical path reaches the kernel.
 */
int open(const char *name, int flags, ...)
{
	CHECK(vm);
	if (!strcmp(name, "/dev/mem")) {
		CHECK(flags == 0x101002 && !arena && board_fd < 0);
		board_fd = open64("/dev/zero", 2);
		CHECK(board_fd >= 0);
		return board_fd;
	}
	CHECK(!strcmp(name, "/dev/vpu") && flags == 2 && vpu_fd < 0);
	vpu_fd = open64(name, flags);
	return vpu_fd;
}

void *mmap(void *start, u32 len, int prot, int flags, int fd, u32 offset)
{
	if (board_fd >= 0 && fd == board_fd) {
		unsigned char *base;

		CHECK(vm && !start && len == BOARD_SIZE && prot == 3 && flags == 1);
		CHECK(offset == BOARD_BASE);
		board_fd = -1;
		/* Guard both ends of the constructor's private workspace. */
		base = mmap64(0, len + 2 * PAGE, 0, 0x22, -1, 0);
		CHECK(base != (void *)-1);
		arena = base + PAGE;
		CHECK(!mprotect(arena, len, 3));
		return arena;
	}
	CHECK((fd == -1 && (flags & 0x20)) || (fd >= 0 && fd == vpu_fd));
	return mmap64(start, len, prot, flags, fd, offset);
}

/* Bellagio 1.1 on the receiver uses a 112-byte port definition and
 * 88-byte buffer headers. Indices are the 8.11 ARM function table's.
 */
enum {
	LOADED = 1, IDLE, EXECUTING, PAUSED,
	SET_STATE = 0, FLUSH = 1, VERSION = 0x101,
	VIDEO_INIT = 0x01000004, PORT_DEF = 0x02000001, VIDEO_FORMAT = 0x06000001,
	BAD_PARAMETER = 0x80001005, NO_MORE = 0x8000100e, BAD_PORT = 0x8000101b,
};

struct port {
	u32 size, version, index, direction, count, minimum, bytes;
	u32 enabled, populated, domain, mime, native, width, height;
	u32 video[9], coding, color, tail[3];
};
struct header {
	u32 size, version;
	unsigned char *data;
	u32 capacity, filled, offset, tail[16];
};
struct component {
	u32 size, version;
	void *priv, *app, *get_version;
	u32 (*command)(struct component *, u32, u32, void *);
	u32 (*get)(struct component *, u32, void *);
	u32 (*set)(struct component *, u32, void *);
	void *get_config, *set_config, *extension;
	u32 (*state)(struct component *, u32 *);
	void *tunnel;
	u32 (*use)(struct component *, struct header **, u32, void *, u32, void *);
	u32 (*allocate)(struct component *, struct header **, u32, void *, u32);
	u32 (*release)(struct component *, u32, struct header *);
	u32 (*empty)(struct component *, struct header *);
	u32 (*fill)(struct component *, struct header *);
	void *callbacks, *deinit, *egl;
	u32 (*role)(struct component *, char *, u32);
};
struct callbacks {
	u32 (*event)(struct component *, void *, u32, u32, u32, void *);
	u32 (*empty)(struct component *, void *, struct header *);
	u32 (*fill)(struct component *, void *, struct header *);
};
_Static_assert(sizeof(struct component) == 88, "OMX_COMPONENTTYPE");
_Static_assert(sizeof(struct port) == 112, "OMX_PARAM_PORTDEFINITIONTYPE");
_Static_assert(sizeof(struct header) == 88, "OMX_BUFFERHEADERTYPE");

extern u32 OMX_Init(void), OMX_Deinit(void), OMX_FreeHandle(struct component *);
extern u32 OMX_GetHandle(struct component **, const char *, void *, struct callbacks *);
extern u32 OMX_ComponentNameEnum(char *, u32, u32);
extern u32 OMX_GetRolesOfComponent(const char *, u32 *, char **);

static const char avc[] = "OMX.vpu.video_decoder.avc";
static struct component *decoder;
static struct port ports[2];
static struct header *buffers[2][6];
static u32 pending, returned;

static u32 event(struct component *c, void *app, u32 type, u32 command, u32 value, void *data)
{
	(void)app;
	(void)data;
	CHECK(c == decoder && type == 0 && (command == SET_STATE || command == FLUSH));
	CHECK(__atomic_exchange_n(&pending, 0, __ATOMIC_ACQ_REL) ==
	      ((command + 1) << 16 | value));
	return 0;
}

static u32 give_back(struct component *c, struct header *h, u32 n)
{
	u32 i;

	CHECK(c == decoder && h);
	for (i = 0; i < ports[n].count && buffers[n][i] != h; i++)
		;
	CHECK(i < ports[n].count);
	CHECK(h->filled == (n ? 0 : sizeof(annex_b)));
	if (!n)
		CHECK(!memcmp(h->data, annex_b, sizeof(annex_b)));
	CHECK(!(__atomic_fetch_or(&returned, 1U << i, __ATOMIC_ACQ_REL) & (1U << i)));
	return 0;
}

static u32 empty_done(struct component *c, void *app, struct header *h)
{
	(void)app;
	return give_back(c, h, 0);
}

static u32 fill_done(struct component *c, void *app, struct header *h)
{
	(void)app;
	return give_back(c, h, 1);
}

static void send(u32 cmd, u32 value)
{
	CHECK(!__atomic_exchange_n(&pending, (cmd + 1) << 16 | value, __ATOMIC_ACQ_REL));
	CHECK(!decoder->command(decoder, cmd, value, 0));
}

static void wait_state(u32 expected)
{
	u32 state;

	for (u32 i = 0; i < 3000 && __atomic_load_n(&pending, __ATOMIC_ACQUIRE); i++)
		usleep(1000);
	CHECK(!__atomic_load_n(&pending, __ATOMIC_ACQUIRE));
	CHECK(!decoder->state(decoder, &state) && state == expected);
}

static void configure(void)
{
	u32 info[4] = { sizeof(info), VERSION };
	struct port bad = { .size = 96, .version = VERSION };

	CHECK(!decoder->get(decoder, VIDEO_INIT, info) && info[2] == 2 && !info[3]);
	CHECK(decoder->get(decoder, PORT_DEF, &bad) == BAD_PARAMETER);
	bad.size = sizeof(bad);
	bad.index = 2;
	CHECK(decoder->get(decoder, PORT_DEF, &bad) == BAD_PORT);
	for (u32 n = 0; n < 2; n++) {
		struct port *p = &ports[n];
		u32 format[7] = { sizeof(format), VERSION, n };

		p->size = sizeof(*p);
		p->version = VERSION;
		p->index = n;
		CHECK(!decoder->get(decoder, PORT_DEF, p));
		CHECK(p->direction == n && p->enabled && !p->populated && p->domain == 1);
		CHECK(p->count == (n ? 6U : 4U) && p->minimum == (n ? 1U : 4U));
		CHECK(!decoder->get(decoder, VIDEO_FORMAT, format));
		CHECK(format[4] == (n ? 0U : 7U) && format[5] == (n ? 27U : 0U));
		CHECK(p->coding == format[4] && p->color == format[5]);
		/* Keep all component-owned buffers within the original VDI pool. */
		p->width = p->height = 64;
		p->bytes = n ? 6144 : 16384;
		CHECK(!decoder->set(decoder, PORT_DEF, p));
	}
	for (u32 n = 0; n < 2; n++) {
		struct port *p = &ports[n];

		CHECK(!decoder->get(decoder, PORT_DEF, p));
		CHECK(p->width == 64 && p->height == 64 && p->bytes == (n ? 6144U : 16384U));
		CHECK(p->count == (n ? 6U : 4U));
	}
}

static void exercise(int use)
{
	static unsigned char output[6][6144];
	struct component *c = decoder;
	struct buffer spare = { .size = 0x90000 };

	send(SET_STATE, IDLE);
	for (u32 n = 0; n < 2; n++) {
		for (u32 i = 0; i < ports[n].count; i++) {
			struct header **slot = &buffers[n][i];
			u32 bytes = ports[n].bytes;

			if (use) {
				/* 8.11 FreeBuffer +0x989c calls g_free on supplied
				 * input memory. Output memory remains caller-owned.
				 */
				void *data = n ? output[i] : g_malloc(bytes);

				CHECK(data && !c->use(c, slot, n, 0, bytes, data));
				CHECK(*slot && (*slot)->data == data);
			} else {
				CHECK(!c->allocate(c, slot, n, 0, bytes));
			}
			CHECK(*slot && (*slot)->size == sizeof(struct header));
			CHECK((*slot)->data && (*slot)->capacity == bytes);
		}
	}
	wait_state(IDLE);
	send(SET_STATE, EXECUTING);
	wait_state(EXECUTING);
	send(SET_STATE, PAUSED);
	wait_state(PAUSED);

	/* Keep the queues separate. No decode is started or completed. */
	for (u32 n = 0; n < 2; n++) {
		__atomic_store_n(&returned, 0, __ATOMIC_RELEASE);
		for (u32 i = 0; i < ports[n].count; i++) {
			struct header *h = buffers[n][i];

			h->offset = 0;
			h->filled = n ? 0 : sizeof(annex_b);
			if (!n)
				memcpy(h->data, annex_b, sizeof(annex_b));
			CHECK(!(n ? c->fill : c->empty)(c, h));
		}
		send(FLUSH, n);
		wait_state(PAUSED);
		CHECK(__atomic_load_n(&returned, __ATOMIC_ACQUIRE) == (1U << ports[n].count) - 1);
	}
	CHECK(!vdi_read_register(0, COMMAND) && !vdi_read_register(0, BUSY));
	send(SET_STATE, EXECUTING);
	wait_state(EXECUTING);
	send(SET_STATE, IDLE);
	wait_state(IDLE);
	send(SET_STATE, LOADED);
	for (u32 n = 0; n < 2; n++) {
		for (u32 i = 0; i < ports[n].count; i++) {
			CHECK(!c->release(c, n, buffers[n][i]));
			buffers[n][i] = 0;
		}
	}
	wait_state(LOADED);
	/* All 36 remaining 16 KiB units must be available again. */
	CHECK(!vdi_allocate_dma_memory(0, &spare));
	vdi_free_dma_memory(0, &spare);
}

static void get_decoder(void)
{
	static struct callbacks callbacks = { event, empty_done, fill_done };
	char role[128];
	int peer = fork(), status;

	CHECK(peer >= 0);
	if (!peer) {
		/* Acknowledge only VPU_Init's boot request in the RAM registers. */
		alarm(8);
		while (vdi_read_register(0, RUN) != 1)
			usleep(1000);
		CHECK(vdi_read_register(0, BUSY) == 1 && !vdi_read_register(0, COMMAND));
		vdi_write_register(0, PC, 1);
		vdi_write_register(0, BUSY, 0);
		_exit(0);
	}
	CHECK(!OMX_GetHandle(&decoder, avc, 0, &callbacks));
	CHECK(waitpid(peer, &status, 0) == peer && !status);
	CHECK(decoder && decoder->size == sizeof(*decoder) && decoder->version == VERSION);
	CHECK(!decoder->role(decoder, role, 0) && !strcmp(role, avc));
	CHECK(arena && _G_VpuDecInfo[18] == (u32)arena && _G_VpuDecInfo[20] == BOARD_SIZE);
	CHECK(_G_VpuDecInfo[22] == BOARD_BASE);
	CHECK(vdi_read_register(0, CODE) == _G_VpuDecInfo[3]);
	CHECK(vdi_read_register(0, WORK) == _G_VpuDecInfo[4]);
	CHECK(vdi_read_register(0, PARAM) == _G_VpuDecInfo[5]);
	wait_state(LOADED);
}

void _start(void)
{
	char name[128], *roles[] = { name };
	u32 count = 0, found = 0;
	unsigned char page;
	int fd = open64("/sys/class/misc/vpu/vm_irq", 1);

	CHECK(fd >= 0 && !close(fd));
	vm = 1;
	alarm(20);
	CHECK(!setenv("OMX_BELLAGIO_REGISTRY", "/vpu-omx/registry", 1));
	CHECK(!setenv("BELLAGIO_SEARCH_PATH", "/vpu-omx", 1));
	CHECK(!OMX_Init());
	for (u32 i = 0; i < 20; i++) {
		CHECK(!OMX_ComponentNameEnum(name, sizeof(name), i));
		found += !strcmp(name, avc);
	}
	CHECK(found == 1 && OMX_ComponentNameEnum(name, sizeof(name), 20) == NO_MORE);
	CHECK(!OMX_GetRolesOfComponent(avc, &count, 0) && count == 1);
	CHECK(!OMX_GetRolesOfComponent(avc, &count, roles) && !strcmp(name, "video_decoder.avc"));
	CHECK(!vdi_init(0) && !vdi_read_register(0, PC));
	get_decoder();
	configure();
	exercise(0);
	exercise(1);
	CHECK(!OMX_FreeHandle(decoder));
	CHECK(mincore(arena, PAGE, &page) == -1 && *__errno_location() == 12);
	CHECK(!munmap(arena - PAGE, PAGE) && !munmap(arena + BOARD_SIZE, PAGE));
	CHECK(!vdi_get_instance_num(0) && !vdi_release(0));
	CHECK(!OMX_Deinit());
	SAY("AVH-VPU-OMX-PASS");
	_exit(0);
}
