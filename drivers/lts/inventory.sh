#!/usr/bin/env bash
# This compares build artifacts and Kconfig. A name match does not prove an ABI.
set -euo pipefail
export LC_ALL=C
stock=$1/lib/modules/3.14.19 root=$2 out=$3 kernel=$4
mapfile -t modules < <(cd "$stock" && find . -name '*.ko' -printf '%P\n' | sort)
mapfile -t builtins < "$stock/modules.builtin"
[[ ${#modules[@]} == 35 && ${#builtins[@]} == 128 ]] || {
    echo 'Unexpected 8.11 module inventory' >&2; exit 1;
}
declare -A builtin
while read -r item; do builtin[${item##*/}]=$item; done < "$kernel/modules.builtin"
printf 'stock_type\tstock_path\tclassification\tbuild_evidence\n'
classify() {
    local source=$1 path=$2 module=${2##*/} kind evidence flag='' port=''
    case $path in
        kernel/arch/arm/mach-gerda/smsc911x.ko) port=gerda-smsc911x ;;
        */8250_mn.ko) port=gerda-uart ;;
        */gpio-gerdac.ko) port=gerda-gpio ;;
        */nor-mn.ko) port=gerda-nor ;;
        */aoa-acs.ko|*/aoa-hid.ko) port=aoa-acs.ko ;;
        */panasonic_udc.ko)
            port=panasonic_udc.ko
            # Require the opt-in MMIO backend as well as the test controller.
            llvm-nm --defined-only "$root/lib/$port" | grep -E ' [tT] pan_probe$' >/dev/null
            ;;
        */g_carplay.ko|*/g_iap2.ko|*/gerda_pcm.ko|*/iscdrv.ko|*/usb_f_iap2.ko|*/vpu.ko|*/i2c-mn.ko)
            port=$module ;;
        # The upstream library plus the board glue built into the same file.
        */ehci-hcd.ko) kind=partial-port
            llvm-nm --defined-only "$root/lib/$module" | grep -E ' [tT] pan_ehci_probe$' >/dev/null ;;
        */xfrm[46]_mode_*.ko) flag=XFRM ;;
        */sha1_generic.ko) flag=CRYPTO_SHA1 ;;
        */serial_core.ko) flag=SERIAL_CORE ;;
        */inet6_hashtables.ko) flag=IPV6 ;;
        */unix.ko) flag=UNIX ;;
        */bitrev.ko) flag=BITREVERSE ;;
        */deadline-iosched.ko) flag=MQ_IOSCHED_DEADLINE ;;
        */crypto_blkcipher.ko) flag=CRYPTO_SKCIPHER ;;
        */crc32c.ko) module=crc32c-cryptoapi.ko; kind=renamed ;;
        */arc4.ko) module=libarc4.ko; kind=library-only ;;
        # Removed kernel-internal APIs. Verify the modern facilities in
        # this build without claiming matching symbols or on-wire formats.
        */chainiv.ko)   kind=retired-api; module=echainiv.ko ;;
        */eseqiv.ko)    kind=retired-api; module=seqiv.ko ;;
        */crypto_wq.ko) kind=retired-api; module=cryptd.ko ;;
        */krng.ko)      kind=retired-api; module=drbg.ko ;;
        */pcompress.ko) kind=retired-api; module=crypto_acompress.ko ;;
        */inet_lro.ko)
            kind=retired-api; evidence=net/core/gro.o
            [[ -s $kernel/$evidence ]] ;;
    esac
    if [[ $port == *.ko ]]; then
        module=$port
        kind=${kind:-partial-port}
    elif [[ -n $port ]]; then
        kind=partial-port
        evidence=drivers/avh-gerda/$port.o
        [[ -s $kernel/$evidence ]]
    elif [[ -n $flag ]]; then
        kind=upstream-feature
        evidence=CONFIG_$flag=y
        grep -Fxq "$evidence" "$out/kernel.config"
    fi
    if [[ -z ${evidence:-} ]]; then
        if [[ -s $root/lib/$module ]]; then
            kind=${kind:-upstream-module}
            grep -qxF "$module" "$out/modules.txt"
            evidence=lib/$module
        elif [[ -v "builtin[$module]" ]]; then
            kind=${kind:-upstream-builtin}
            evidence=${builtin[$module]}
        else
            echo "Unclassified stock driver $path" >&2; exit 1
        fi
    fi
    printf '%s\t%s\t%s\t%s\n' "$source" "$path" "$kind" "$evidence"
}
[[ -s $root/lib/raid_class.ko ]]
awk '$2 == "raid_class_attach" && $3 == "drivers/scsi/raid_class" { found=1 } END { exit !found }' "$out/Module.symvers" ||
    { echo 'Missing SCSI RAID export' >&2; exit 1; }
for symbol in vchan_init gro_receive_skb crypto_alloc_acomp crypto_alloc_rng; do
    awk -v s="$symbol" '$2 == s && $3 == "vmlinux" { found=1 } END { exit !found }' "$out/Module.symvers" ||
        { echo "Missing kernel export $symbol" >&2; exit 1; }
done
for item in "${modules[@]}"; do classify module "$item"; done
for item in "${builtins[@]}"; do classify builtin "$item"; done
