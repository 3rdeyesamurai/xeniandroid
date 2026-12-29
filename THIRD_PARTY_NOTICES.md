# Third-Party Notices

Third-party Rust crates compiled into `libxenia_android_core.so` (and so shipped in the APK), per ADR-0012 rule 9.
The list is the output of `cargo tree --locked -p xenia-android-runtime -e normal --format "{p} {l}"` in
`emulator-core/src/main/rust`, without the workspace's own crates. Update it whenever that output changes.

The Xenia core and the other C/C++ dependencies are listed with their pins in `third_party/README.md`. The C and
C++ libraries that ship in the APK as separate files are in the section "C and C++ libraries shipped in the APK"
below.

## rtrb 0.4.1

- Source: <https://github.com/mgeier/rtrb> (crates.io `rtrb` 0.4.1)
- Authors: Stjepan Glavina, Matthias Geier
- License: MIT OR Apache-2.0. This project uses it under the MIT license, reproduced below from the crate's
  `LICENSE-MIT`.

```
Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
```

# C and C++ libraries shipped in the APK

## libadrenotools (`lib/arm64-v8a/libadrenotools.so`, `libhook_impl.so`, `libmain_hook.so`)

- Source: <https://github.com/bylaws/libadrenotools>, commit `8fae8ce254dfc1344527e05301e43f37dea2df80`, vendored in
  `third_party/libadrenotools/` (ADR-0013) with patch `0002-hook-impl-check-load-status.patch`
  (<https://github.com/bylaws/libadrenotools/pull/27>, head `2b227dd57b39e5ff29112e734ea05458b21161cf`).
- License: BSD-2-Clause, reproduced below from the repository's `LICENSE`.

```
BSD 2-Clause License

Copyright (c) 2021, Billy Laws

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

`src/hook/kgsl.h` (compiled into `libadrenotools.so` and `libhook_impl.so` for its ioctl and structure definitions)
is the Qualcomm KGSL kernel UAPI header: `SPDX-License-Identifier: GPL-2.0 WITH Linux-syscall-note`, Copyright (c)
2018-2021, The Linux Foundation; Copyright (c) 2022 Qualcomm Innovation Center, Inc. The Linux-syscall-note exempts
user-space programs that use the kernel's interfaces through such headers from the GPL.

## liblinkernsbypass (compiled into `libadrenotools.so` and `libhook_impl.so`)

- Source: <https://github.com/bylaws/liblinkernsbypass>, commit `aa3975893d83ef1bc84c321ec60c65fbf1287887` (the
  submodule pin of libadrenotools above), vendored in `third_party/libadrenotools/lib/linkernsbypass/` with patch
  `0001-linkernsbypass-resolve-on-first-use.patch` (<https://github.com/bylaws/liblinkernsbypass/pull/6>, head
  `6b3451824a4cc7a2859f3b2306661987d522c5e6`) and this project's own patch
  `0003-linkernsbypass-seal-memfd-and-check-errors.patch`.
- License: BSD-2-Clause, reproduced below from the repository's `LICENSE`.

```
BSD 2-Clause License

Copyright (c) 2021, Billy Laws

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## Mesa Turnip driver (`assets/drivers/turnip-a8xx-pinned.zip`, library `vulkan.ad08xx.so`)

- Source: Mesa 3D Graphics Library, <https://gitlab.freedesktop.org/mesa/mesa>. The bundled binary reports
  `Mesa 26.0.0-devel (git-9a720fe0e4)`; it was built by a third party (`K11MCH1/AdrenoToolsDrivers`, release
  `v26.0.0-rc08`) from a Turnip A8xx merge-request branch. The package carries no license file.
- License: Mesa states that "most of the Mesa code is licensed under MIT license, but individual files may have
  their own licenses" (`docs/license.rst`). The Turnip sources carry per-file copyright notices, for example
  Copyright © 2016 Red Hat, Copyright © 2016 Bas Nieuwenhuizen and Copyright © 2015 Intel Corporation
  (`src/freedreno/vulkan/tu_device.cc`); every source file names its own holders. Commit `9a720fe0e4` is not on
  Mesa's `main`, so the per-file licenses of this exact build were not checked. The MIT license text, from Mesa's
  `licenses/MIT`:

```
Permission is hereby granted, free of charge, to any person obtaining a
copy of this software and associated documentation files (the "Software"),
to deal in the Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, sublicense,
and/or sell copies of the Software, and to permit persons to whom the
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
```
