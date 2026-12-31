// SPDX-License-Identifier: LGPL-2.1-or-later
// Arm RTABI32 section 5.3.2. Clang can emit these calls for packed H.264
// fields under -mno-unaligned-access. Compile with -ffreestanding so memcpy
// remains an out-of-line call, including inside these helpers.
#include <string.h>

long long __aeabi_uread8(const void *address)
{
	long long value;
	memcpy(&value, address, sizeof(value));
	return value;
}

long long __aeabi_uwrite8(long long value, void *address)
{
	memcpy(address, &value, sizeof(value));
	return value;
}
