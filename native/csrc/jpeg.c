/* Decodes a JPEG with libjpeg-turbo (as mozjpeg-sys builds it). The library
 * reports an error through a function that must not return, which Rust
 * without unwinding cannot provide; here it becomes a return value. */

#include <setjmp.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "jpeglib.h"
#include "jerror.h"

struct failure {
    struct jpeg_error_mgr base;
    jmp_buf back;
    char text[JMSG_LENGTH_MAX];
};

static void fail(j_common_ptr c)
{
    struct failure *f = (struct failure *)c->err;
    c->err->format_message(c, f->text);
    longjmp(f->back, 1);
}

static void silent(j_common_ptr c)
{
    (void)c;
}

/* RGB pixels at the smallest of the library's fast scales (1, 1/2, 1/4, 1/8)
 * that still covers `cover_w` x `cover_h`; the caller frees them. `size`:
 * the picture's own width and height, then the decoded ones. Returns 0, or 1
 * with the reason in `why`. */
int kpuppy_jpeg(const unsigned char *data, unsigned long length, unsigned cover_w, unsigned cover_h,
                unsigned long max_pixels, unsigned char **pixels, unsigned size[4], char *why, size_t why_length)
{
    struct jpeg_decompress_struct c;
    struct failure f;
    unsigned char *volatile out = NULL;

    memset(&c, 0, sizeof c);
    memset(&f, 0, sizeof f);
    c.err = jpeg_std_error(&f.base);
    f.base.error_exit = fail;
    f.base.output_message = silent;
    if (setjmp(f.back)) {
        free(out);
        jpeg_destroy_decompress(&c);
        snprintf(why, why_length, "%s", f.text);
        return 1;
    }
    jpeg_create_decompress(&c);
    jpeg_mem_src(&c, (unsigned char *)data, length);
    jpeg_read_header(&c, TRUE);
    size[0] = c.image_width;
    size[1] = c.image_height;

    c.out_color_space = JCS_RGB;
    c.scale_num = 1;
    c.scale_denom = 1;
    while (c.scale_denom < 8 && c.image_width / (c.scale_denom * 2) >= cover_w &&
           c.image_height / (c.scale_denom * 2) >= cover_h)
        c.scale_denom *= 2;
    jpeg_start_decompress(&c);
    size[2] = c.output_width;
    size[3] = c.output_height;
    if (c.output_components != 3 || (unsigned long)c.output_width * c.output_height > max_pixels)
        ERREXIT1(&c, JERR_IMAGE_TOO_BIG, (unsigned)max_pixels);
    size_t row = (size_t)c.output_width * 3;
    out = malloc(row * c.output_height);
    if (out == NULL)
        ERREXIT1(&c, JERR_OUT_OF_MEMORY, 0);
    while (c.output_scanline < c.output_height) {
        JSAMPROW rows[8];
        for (int i = 0; i < 8; i++) {
            unsigned y = c.output_scanline + i;
            if (y >= c.output_height)
                y = c.output_height - 1;
            rows[i] = out + row * y;
        }
        JDIMENSION left = c.output_height - c.output_scanline;
        jpeg_read_scanlines(&c, rows, left < 8 ? left : 8);
    }
    jpeg_finish_decompress(&c);
    jpeg_destroy_decompress(&c);
    *pixels = out;
    return 0;
}
