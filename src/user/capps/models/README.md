# Test models

Model files are not committed to the repository. Before building the model
image, place the llama2.c checkpoint and tokenizer in this directory with the
fixed names:

```text
stories260K.bin    checkpoint
tok512.bin         tokenizer
```

Download URLs:

```text
https://huggingface.co/karpathy/tinyllamas/resolve/main/stories260K/stories260K.bin
https://huggingface.co/karpathy/tinyllamas/resolve/main/stories260K/tok512.bin
```

`scripts/download-models.sh` downloads both files here. After both files are
present, run:

```sh
meson setup build
meson compile -C build qemu-models-smp-2
```

The files are explicitly packed into the model FAT disk used by
`qemu-models-smp-2`. Without them, the ordinary images still build and the
llama2 test reports a skip.
