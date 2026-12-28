"""Protocol checks for the local clock. No compositor required."""
import struct
import unittest

from surface import Surface


def request(obj, opcode, *args):
    return struct.pack("=IHH"+"I"*len(args), obj, opcode, 8+4*len(args), *args)


def window():
    name = b"xdg_wm_base\x00"
    words = struct.unpack("=III", name)
    return b"".join([
        request(1,1,2),                     # display.get_registry
        request(2,0,15,len(name),*words,5,3),
        request(3,2,4,5),                   # shell.get_xdg_surface
        request(4,1,6),                     # xdg_surface.get_toplevel
        request(5,6),                       # Initial commit has no buffer.
    ])


class SurfaceTest(unittest.TestCase):
    def test_only_top_level_with_attached_buffer(self):
        s = Surface()
        self.assertEqual(s.submitted(window()), 0)
        self.assertEqual(s.submitted(request(7,1,8,0,0)+request(7,6)), 0)
        self.assertEqual(s.submitted(request(5,1,0,0,0)+request(5,6)), 0)
        self.assertEqual(s.submitted(request(5,1,9,0,0)), 0)
        self.assertEqual(s.submitted(request(5,6)), 1)
        self.assertEqual(s.submitted(request(5,6)), 0)

    def test_fragmentation_and_batching(self):
        frame = request(5,1,9,0,0)+request(5,6)
        raw = window()+frame*4
        for chunk in range(1,len(raw)+1):
            s = Surface()
            self.assertEqual(sum(s.submitted(raw[i:i+chunk])
                                 for i in range(0,len(raw),chunk)), 4)


if __name__ == "__main__":
    unittest.main()
