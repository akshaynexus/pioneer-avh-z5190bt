/* SPDX-License-Identifier: GPL-2.0-only */
/* Included by board-test.c in the two-CPU SRAM fixture only. */
extern int pipe(int *fds);
extern int sched_setaffinity(int pid, unsigned int size, const unsigned long *cpus);

static void gpio_vm_only(void)
{
	char name[sizeof("pioneer,gerda-gpio-vm")];
	int fd = open("/proc/device-tree/gpio@48003000/compatible", O_RDONLY);

	CHECK(fd >= 0 && read(fd, name, sizeof(name)) == sizeof(name));
	CHECK(!name[sizeof(name) - 1] && !strcmp(name, "pioneer,gerda-gpio-vm"));
	CHECK(!close(fd));
}

static void gpio_ownership(int chip)
{
	struct gpio_v2_line_info line = { .offset = 150 };
	struct gpio_v2_line_request group = {
		.offsets = { 149, 150 }, .num_lines = 2, .consumer = "gerda-conflict",
	};

	CHECK(!ioctl(chip, GPIO_V2_GET_LINEINFO_IOCTL, &line));
	CHECK(line.flags & GPIO_V2_LINE_FLAG_USED);
	CHECK(!strcmp(line.consumer, "gerdac-backup"));
	/* A conflict in the second slot must release the first descriptor. */
	CHECK(ioctl(chip, GPIO_V2_GET_LINE_IOCTL, &group) < 0);
	CHECK(*__errno_location() == EBUSY);
	group.num_lines = 1;
	CHECK(!ioctl(chip, GPIO_V2_GET_LINE_IOCTL, &group));
	CHECK(!close(group.fd));

	/* The backup IRQ is dedicated. There is no edge IRQ per GPIO. */
	group.offsets[0] = 194;
	group.config.flags = GPIO_V2_LINE_FLAG_INPUT | GPIO_V2_LINE_FLAG_EDGE_RISING;
	CHECK(ioctl(chip, GPIO_V2_GET_LINE_IOCTL, &group) < 0);
	CHECK(*__errno_location() == ENXIO);
	group.config.flags = GPIO_V2_LINE_FLAG_INPUT | GPIO_V2_LINE_FLAG_OUTPUT;
	CHECK(ioctl(chip, GPIO_V2_GET_LINE_IOCTL, &group) < 0);
	CHECK(*__errno_location() == EINVAL);
}

static void gpio_vectors(int chip)
{
	/* Cover seven banks, including 31, 192, 193 and 194. QEMU supplies
	 * high inputs on pins 0, 31 and 194, and a low input on pin 3.
	 */
	const __u64 initial = 0x9966cc3355aaaa55ULL;
	const __u64 input = (1ULL << 63) | (1ULL << 10) | 3;
	struct gpio_v2_line_request req = {
		.num_lines = 64, .consumer = "gerda-vector",
		.config = {
			.flags = GPIO_V2_LINE_FLAG_OUTPUT, .num_attrs = 2,
			.attrs = {
				{ .attr = { .id = GPIO_V2_LINE_ATTR_ID_FLAGS,
					    .flags = GPIO_V2_LINE_FLAG_INPUT |
						     GPIO_V2_LINE_FLAG_ACTIVE_LOW },
				  .mask = input },
				{ .attr = { .id = GPIO_V2_LINE_ATTR_ID_OUTPUT_VALUES,
					    .values = initial }, .mask = ~0ULL },
			},
		},
	};
	struct gpio_v2_line_values val = { .mask = ~0ULL };
	__u64 expected = (initial & ~input) | 2;

	for (int i = 0; i < 64; i++)
		req.offsets[i] = i * 3;
	req.offsets[10] = 31;
	req.offsets[50] = 149; /* skip the reserved latch */
	for (int i = 61; i < 64; i++)
		req.offsets[i] = i + 131;
	CHECK(!ioctl(chip, GPIO_V2_GET_LINE_IOCTL, &req));
	CHECK(!ioctl(req.fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &val));
	CHECK(val.bits == expected);
	val.bits = ~expected;
	CHECK(ioctl(req.fd, GPIO_V2_LINE_SET_VALUES_IOCTL, &val) < 0);
	CHECK(*__errno_location() == EPERM);
	CHECK(!ioctl(req.fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &val) && val.bits == expected);

	req.config.attrs[0].attr.flags = GPIO_V2_LINE_FLAG_OUTPUT | GPIO_V2_LINE_FLAG_ACTIVE_LOW;
	req.config.attrs[0].mask = 0xaaaaaaaaaaaaaaaaULL;
	CHECK(!ioctl(req.fd, GPIO_V2_LINE_SET_CONFIG_IOCTL, &req.config));
	CHECK(!ioctl(req.fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &val) && val.bits == initial);
	val.mask = 0x8001000180010081ULL;
	val.bits = ~initial;
	expected = initial ^ val.mask;
	CHECK(!ioctl(req.fd, GPIO_V2_LINE_SET_VALUES_IOCTL, &val));
	CHECK(!ioctl(req.fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &val));
	CHECK(val.bits == (expected & val.mask));
	val.mask = ~0ULL;
	CHECK(!ioctl(req.fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &val) && val.bits == expected);
	val.mask = 0;
	CHECK(ioctl(req.fd, GPIO_V2_LINE_SET_VALUES_IOCTL, &val) < 0);
	CHECK(*__errno_location() == EINVAL);
	CHECK(ioctl(req.fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &val) < 0);
	CHECK(*__errno_location() == EINVAL);
	CHECK(!close(req.fd));
	SAY("AVH-GERDA-GPIO-VECTOR-PASS");
}

static unsigned int gpio_pattern(unsigned int round, int peer)
{
	return round * 0x9e3779b1U ^ (peer ? 0xaaaaaaaaU : 0x55555555U);
}

static void gpio_concurrent(int chip)
{
	struct gpio_v2_line_request req[2] = {};
	int ready[2], start[2], children[2];
	const unsigned int rounds = 256;
	char byte;

	CHECK(!pipe(ready) && !pipe(start));
	for (int peer = 0; peer < 2; peer++) {
		req[peer].num_lines = 32;
		req[peer].config.flags = GPIO_V2_LINE_FLAG_OUTPUT;
		for (int i = 0; i < 32; i++)
			req[peer].offsets[i] = 2 * i + peer;
		CHECK(!ioctl(chip, GPIO_V2_GET_LINE_IOCTL, &req[peer]));
	}
	/* Disjoint owners update alternate bits of the same two registers.
	 * Synchronize after pinning the writers to different guest CPUs.
	 */
	for (int peer = 0; peer < 2; peer++) {
		struct gpio_v2_line_values val = { .mask = 0xffffffffU };
		unsigned long cpus = 1UL << peer;
		int fd = req[peer].fd;

		children[peer] = fork();
		CHECK(children[peer] >= 0);
		if (children[peer])
			continue;
		CHECK(!close(ready[0]) && !close(start[1]));
		CHECK(!sched_setaffinity(0, sizeof(cpus), &cpus));
		CHECK(write(ready[1], "r", 1) == 1 && read(start[0], &byte, 1) == 1);
		for (unsigned int i = 1; i <= rounds; i++) {
			unsigned int expected = gpio_pattern(i, peer);

			val.bits = expected;
			CHECK(!ioctl(fd, GPIO_V2_LINE_SET_VALUES_IOCTL, &val));
			CHECK(!ioctl(fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &val));
			CHECK(val.bits == expected);
		}
		_exit(0);
	}
	CHECK(!close(ready[1]) && !close(start[0]));
	CHECK(read(ready[0], &byte, 1) == 1 && read(ready[0], &byte, 1) == 1);
	CHECK(write(start[1], "go", 2) == 2);
	CHECK(!close(ready[0]) && !close(start[1]));
	for (int peer = 0; peer < 2; peer++) {
		int status;

		CHECK(waitpid(children[peer], &status, 0) == children[peer] && !status);
	}
	for (int peer = 0; peer < 2; peer++) {
		struct gpio_v2_line_values val = { .mask = 0xffffffffU };

		CHECK(!ioctl(req[peer].fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &val));
		CHECK(val.bits == gpio_pattern(rounds, peer));
		CHECK(!close(req[peer].fd));
	}
	SAY("AVH-GERDA-GPIO-SMP-PASS");
}
