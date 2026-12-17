# Audio effects credits

Mico implements original Rust dynamics and EQ processors. Design references include [ZL Compressor](https://github.com/ZL-Audio/ZLCompressor) and [ZL Equalizer](https://github.com/ZL-Audio/ZLEqualizer) by ZL Audio, Giannoulis, Massberg and Reiss (Digital Dynamic Range Compressor Design, 2012), and Robert Bristow-Johnson’s [Audio EQ Cookbook](https://www.w3.org/TR/audio-eq-cookbook/). Thanks to [EasyEffects](https://github.com/wwmm/easyeffects) and [Carla](https://kx.studio/Applications:Carla) for effects and hosting workflow inspiration.

## RNNoise

Xiph.Org RNNoise via nnnoiseless 0.5.2 by Joe Neeman and contributors.
Jean-Marc Valin <jmvalin@jmvalin.ca>
Joe Neeman <joeneeman@gmail.com>

Copyright (c) 2020, Joe Neeman
Copyright (c) 2017, Mozilla
Copyright (c) 2007-2017, Jean-Marc Valin
Copyright (c) 2005-2017, Xiph.Org Foundation
Copyright (c) 2003-2004, Mark Borgerding

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

- Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.

- Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

- Neither the name of the Xiph.Org Foundation nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL THE FOUNDATION
OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

# Origin

This crate is a vendored copy of `deep_filter` (folder `libDF`) from
[DeepFilterNet](https://github.com/Rikorose/DeepFilterNet) by Hendrik Schröter, taken without its
history at commit
[`d375b2d`](https://github.com/Rikorose/DeepFilterNet/tree/d375b2d8309e0935d165700c91da9de862a99c31)
(2024-10-17). It's licensed under MIT or Apache-2.0, like the original, see `LICENSE`,
`LICENSE-MIT` and `LICENSE-APACHE`.

The DeepFilterNet3 model in `models/DeepFilterNet3/` is the content of upstream's
`models/DeepFilterNet3_onnx.tar.gz` at the same commit, unpacked and otherwise unchanged. Its
weights are licensed like the code, as upstream's README states since commit
[`7b14b89`](https://github.com/Rikorose/DeepFilterNet/commit/7b14b89) (2026-11-06).

## Changes

`src/lib.rs` and `src/tract.rs` are modified, all other source files of upstream are removed:

- renamed from `deep_filter` (library `df`) to `deep-filter-rt`, the version starts again at 0.1.0
- reduced to the real-time inference: the training, dataset and augmentation code, the transforms,
  the C API, the WASM bindings, the logging bridge and the binaries are removed, and with them all
  features but `timings`
- the model is embedded from its unpacked files: `DfParams::new` takes a model directory and
  `DfParams::from_bytes` the config and the three ONNX files instead of a `tar.gz` archive
- updated to tract 0.23 (from 0.21), ndarray 0.17 (from 0.15) and itertools 0.15, edition 2024
- unused functions removed, clippy and rustfmt fixes, typos in comments fixed
- the inline unit tests are replaced by `tests/model.rs`

The changes after this are in the history of the repository.

The MIT License (MIT)
Copyright (c) 2021 Hendrik Schröter

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
