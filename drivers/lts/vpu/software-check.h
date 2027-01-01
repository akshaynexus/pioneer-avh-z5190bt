/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef AVH_SOFTWARE_CHECK_H
#define AVH_SOFTWARE_CHECK_H

#include "vpu-test.h"

/* Decode the captured bytes after closing VDI. Start the reader before
 * writing, since a long submission can exceed the guest's pipe capacity.
 */
static void check_pixels(const unsigned char *data, u32 size, const char *expected)
{
	extern int pipe(int *), dup2(int, int), execve(const char *, char *const *, char *const *);
	extern int memcmp(const void *, const void *, u32);
	extern u32 strlen(const char *);
	char *args[] = { "/bin/avh-video-sink", "--check", 0 };
	char *env[] = { 0 };
	char text[128];
	int input[2], output[2], child, status;
	u32 bytes = 0;

	CHECK(!pipe(input) && !pipe(output));
	child = fork();
	CHECK(child >= 0);
	if (!child) {
		if (dup2(input[0], 0) != 0 || dup2(output[1], 2) != 2)
			_exit(1);
		close(input[0]);
		close(input[1]);
		close(output[0]);
		close(output[1]);
		execve(args[0], args, env);
		_exit(1);
	}
	CHECK(!close(input[0]) && !close(output[1]));
	while (bytes < size) {
		int n = write(input[1], data + bytes, size - bytes);

		CHECK(n > 0);
		bytes += n;
	}
	CHECK(!close(input[1]));
	bytes = 0;
	while (bytes < sizeof(text)) {
		int n = read(output[0], text + bytes, sizeof(text) - bytes);

		CHECK(n >= 0);
		if (!n)
			break;
		bytes += n;
	}
	CHECK(!close(output[0]));
	CHECK(waitpid(child, &status, 0) == child && !status);
	CHECK(bytes == strlen(expected) && !memcmp(text, expected, bytes));
	CHECK(write(1, text, bytes) == (int)bytes);
}

#endif
