#!/bin/sh
# usage: run_llvm.sh OUTDIR FILE.c [clang args]: O0 IR (optnone off), the -Oz
# IR, and the passes that changed each function (opt -Oz -print-changed=quiet).
B=/usr/lib/llvm/23/bin
out=$1; f=$2; shift 2
s=$(basename $f .c)
mkdir -p $out
nice -n 10 $B/clang --target=msp430 -funsigned-char -Oz -Xclang -disable-llvm-passes -fno-discard-value-names -S -emit-llvm -o $out/$s.O0.ll "$@" $f 2>$out/$s.err || exit 1
nice -n 10 $B/opt -passes=default\<O2\> -S -o $out/$s.Oz.ll $out/$s.O0.ll -print-changed=quiet 2>&1 | grep -E "^\*\*\* IR Dump After" > $out/$s.changes
