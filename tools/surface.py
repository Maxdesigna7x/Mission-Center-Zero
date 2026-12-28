import struct


class Surface:
    """Read only Wayland object IDs and opcodes. Ignore buffer contents."""
    def __init__(self):
        self.requests = bytearray()
        self.registries = set()
        self.shells = set()
        self.xdg = {}
        self.tops = set()
        self.attached = set()

    def submitted(self, payload):
        count = 0
        self.requests.extend(payload)
        while len(self.requests) >= 8:
            obj, op, size = struct.unpack_from("=IHH", self.requests)
            if size < 8 or size % 4:
                raise ValueError("Bad Wayland message size")
            if len(self.requests) < size:
                break
            data = self.requests[8:size]
            del self.requests[:size]
            def field(offset=0):
                return struct.unpack_from("=I",data,offset)[0]
            if obj == 1 and op == 1:  # wl_display.get_registry
                self.registries.add(field())
            elif obj in self.registries and op == 0:  # bind
                if data[8:8+field(4)].rstrip(b"\0") == b"xdg_wm_base":
                    self.shells.add(field(-4))
            elif obj in self.shells and op == 2:  # get_xdg_surface
                self.xdg[field()] = field(4)
            elif obj in self.xdg and op == 1:  # get_toplevel
                self.tops.add(self.xdg[obj])
            elif obj in self.tops:
                if op == 1 and field():
                    self.attached.add(obj)
                if op == 6 and obj in self.attached:
                    self.attached.remove(obj)
                    count += 1
        return count
