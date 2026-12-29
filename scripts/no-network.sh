#!/usr/bin/env bash
# The program must not be able to use the network. Its own code doesn't, and a library only gets
# in after somebody looks at it and adds it here.
set -euo pipefail

known='alsa alsa-sys bitflags bytemuck byteorder cfg-if cpal dasp_sample itoa libc memchr ogg
proc-macro2 quote ropus rtrb safe_arch serde serde_core serde_derive serde_json syn unicode-ident
wide windows windows-collections windows-core windows-future windows-implement windows-interface
windows-link windows-numerics windows-result windows-strings windows-threading ymd-karaoke zmij'
# The systems that have a package: for others, `cpal` asks for more.
for target in x86_64-pc-windows-msvc x86_64-unknown-linux-gnu; do
  tree=$(cargo tree --locked --target "$target" --edges normal --prefix none | tr -d '\r' | cut -d' ' -f1)
  if grep -vxF "$(tr -s ' \n' '\n' <<<"$known")" <<<"$tree" | sort -u | grep .; then
    echo "look at whether these libraries use the network, and add them to $0" >&2
    exit 1
  fi
done
# `windows` has all of Windows inside, and gives only what is asked for.
features=$(cargo tree --locked --target x86_64-pc-windows-msvc --edges features --invert windows)
if grep -iE 'Win32_Net|WinSock|WinHttp|WinInet|feature "Networking' <<<"$features"; then
  echo "a library asks Windows for the network" >&2
  exit 1
fi
if grep -rnE 'std::net|TcpStream|UdpSocket' src; then
  echo "the program uses the network" >&2
  exit 1
fi
