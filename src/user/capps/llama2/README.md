# llama2.c

`run.c` comes from [karpathy/llama2.c](https://github.com/karpathy/llama2.c),
commit `350e04fe35433e6d2941dce5a1f53308f87058eb`; see the LICENSE file in
this directory.

This directory keeps only the upstream single-file inference program without
modifications. The Meson build uses `build-system/package.py cc` with the
`riscv64-linux-musl-gcc` cross compiler from the repository dev shell to build
a static musl binary and package it into the QEMU FAT disk.

## Model

The test uses TinyStories 260K:

```text
https://huggingface.co/karpathy/tinyllamas/resolve/main/stories260K/stories260K.bin
https://huggingface.co/karpathy/tinyllamas/resolve/main/stories260K/tok512.bin
```

The files are not committed. Download them with `scripts/download-models.sh`
into `src/user/capps/models/`, then run
`meson setup build && meson compile -C build qemu-models-smp-2` to build the
image target with the model FAT disk. When the files are absent, the llama2
test reports a skip.

## Note

Upstream `run.c` reads the weights with `mmap(MAP_PRIVATE, PROT_READ)`, which
depends on AlienOS read-only file mapping support. File-mapping pages are
currently loaded through the VFS file-read path.
