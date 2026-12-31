#include <lzma.h>

lzma_ret lzma_easy_encoder(lzma_stream *stream, uint32_t preset, lzma_check check) {
    const uint32_t cpus = lzma_cputhreads();
    const lzma_mt options = {
        .threads = cpus == 0 ? 1 : cpus > 16 ? 16 : cpus,
        .block_size = 16 << 20,
        .preset = preset,
        .check = check,
    };
    return lzma_stream_encoder_mt(stream, &options);
}
