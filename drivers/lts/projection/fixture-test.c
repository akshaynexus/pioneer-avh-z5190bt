// SPDX-License-Identifier: MIT
#include <assert.h>
#include <fcntl.h>
#include <string.h>
#include <unistd.h>
#include "vexpress.h"

int main(void)
{
    static const char stock[] = "panasonic,gerdac-hwe";
    static const char arm[] = "arm,vexpress,v2p-ca9\0arm,vexpress";
    static const char ids[] = "panasonic,gerdac-hwe\0arm,vexpress,v2p-ca9\0arm,vexpress";
    static const char model[] = "Gerda-C boot test on VExpress";
    static const char first[] = "V2P-CA9";
    assert(avh_vm_identity(arm, sizeof(arm), first, sizeof(first)));
    assert(avh_vm_identity(ids, sizeof(ids), model, sizeof(model)));
    assert(!avh_vm_identity(stock, sizeof(stock), model, sizeof(model)));
    assert(!avh_vm_identity(ids, sizeof(ids), first, sizeof(first)));
    assert(!avh_vm_identity(arm, sizeof(arm), model, sizeof(model)));
    assert(!avh_vm_identity(ids, sizeof(ids) - 1, model, sizeof(model)));
    assert(!avh_vm_identity(ids, sizeof(ids), model, sizeof(model) - 1));
    assert(!avh_vm_identity(ids, -1, model, -1));
    return 0;
}
