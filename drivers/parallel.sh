# Use the top-level GNU make jobserver. Standalone invocations use every
# available CPU unless JOBS is specified. No nested -j32 process pools.
make_args=()
if [[ ${MAKEFLAGS:-} != *--jobserver-* ]];then
    make_args=(-j"${JOBS:-$(nproc)}")
fi
avh_make(){ make "${make_args[@]}" "$@"; }
