#!/usr/bin/env bash
# Align macOS host tools with the x86_64 Linux build environment.
# On Linux this file does nothing. Source after cd to the project root.
if [[ $(uname -s) == Darwin ]]; then
    brew_prefix=/opt/homebrew
    if command -v brew >/dev/null 2>&1; then
        brew_prefix=$(brew --prefix)
    fi
    for cellar in bash make coreutils findutils diffutils util-linux lld llvm gnu-sed gawk; do
        dir="$brew_prefix/opt/$cellar"
        [[ -d $dir ]] || continue
        for sub in libexec/gnubin bin; do
            [[ -d $dir/$sub ]] || continue
            case ":$PATH:" in
                *":$dir/$sub:"*) ;;
                *) PATH="$dir/$sub:$PATH" ;;
            esac
        done
    done
    export PATH
    export LIBRARY_PATH="$brew_prefix/opt/lzo/lib:$brew_prefix/opt/unicorn/lib:$brew_prefix/opt/sdl2/lib${LIBRARY_PATH:+:$LIBRARY_PATH}"
fi
