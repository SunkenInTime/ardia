import argparse
import pathlib
import struct
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import screen_color

MASKS_888 = (0xFF0000, 0x00FF00, 0x0000FF)


def rows(pixels, pad_words=0):
    return b''.join(struct.pack(f'<{len(row) + pad_words}I', *row, *([0] * pad_words)) for row in pixels)


class CountMatchingTest(unittest.TestCase):
    def test_counts_pixels_within_tolerance_on_every_channel(self):
        green = 0x1FA15B
        near = 0x22A45E
        far_blue = 0x1FA170
        data = rows([[green, near, 0x000000], [far_blue, green, 0xFFFFFF]])
        self.assertEqual(screen_color.count_matching(data, 3, 2, 12, MASKS_888, (31, 161, 91), 6), 3)
        self.assertEqual(screen_color.count_matching(data, 3, 2, 12, MASKS_888, (31, 161, 91), 0), 2)

    def test_skips_row_padding(self):
        data = rows([[0x1FA15B, 0x1FA15B], [0x1FA15B, 0x000000]], pad_words=2)
        self.assertEqual(screen_color.count_matching(data, 2, 2, 16, MASKS_888, (31, 161, 91), 0), 3)

    def test_reads_big_endian_images(self):
        data = struct.pack('>2I', 0x1FA15B, 0x000000)
        self.assertEqual(screen_color.count_matching(data, 2, 1, 8, MASKS_888, (31, 161, 91), 0, little_endian=False), 1)

    def test_scales_narrow_channels_to_eight_bits(self):
        masks = (0xF800, 0x07E0, 0x001F)
        white = 0xFFFF
        data = rows([[white]])
        self.assertEqual(screen_color.count_matching(data, 1, 1, 4, masks, (255, 255, 255), 0), 1)

    def test_refuses_data_too_short_for_its_rows(self):
        with self.assertRaises(ValueError):
            screen_color.count_matching(b'\0' * 8, 2, 2, 8, MASKS_888, (0, 0, 0), 0)


class ToPpmTest(unittest.TestCase):
    def test_writes_each_pixel_as_rgb_after_a_p6_header(self):
        data = rows([[0xFF00FF, 0x102030], [0x000000, 0xFFFFFF]], pad_words=1)
        self.assertEqual(screen_color.to_ppm(data, 2, 2, 12, MASKS_888),
                         b'P6\n2 2\n255\n' + bytes([255, 0, 255, 16, 32, 48, 0, 0, 0, 255, 255, 255]))

    def test_scales_narrow_channels_to_eight_bits(self):
        self.assertEqual(screen_color.to_ppm(rows([[0xF800]]), 1, 1, 4, (0xF800, 0x07E0, 0x001F)),
                         b'P6\n1 1\n255\n' + bytes([255, 0, 0]))

    def test_refuses_data_too_short_for_its_rows(self):
        with self.assertRaises(ValueError):
            screen_color.to_ppm(b'\0' * 8, 2, 2, 8, MASKS_888)


class ParseRgbTest(unittest.TestCase):
    def test_reads_three_channels(self):
        self.assertEqual(screen_color.parse_rgb('31,161,91'), (31, 161, 91))

    def test_refuses_anything_else(self):
        for text in ('31,161', '31,161,91,1', 'a,b,c', '31,256,91', '-1,0,0'):
            with self.subTest(text=text), self.assertRaises(argparse.ArgumentTypeError):
                screen_color.parse_rgb(text)


if __name__ == '__main__':
    unittest.main()
