"""Exercise a real Zero window in tools/desktop's private Mutter session."""
import os
from pathlib import Path
import re
import subprocess as sp
import sys
import tempfile
import time
from gi.repository import Gio, GLib

service = "org.gnome.Mutter.RemoteDesktop"


def test_window(exe, minimize=False):
    # Never synthesize input on the user's desktop.
    display = os.environ.get("WAYLAND_DISPLAY", "")
    config = Path(os.environ.get("XDG_CONFIG_HOME", ".")).resolve()
    if not (display.startswith("mc-zero-") and config.parent == Path("build").resolve()
            and config.name.startswith("display.") and "WAYLAND_SOCKET" not in os.environ):
        raise RuntimeError("Run with tools/desktop")
    bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    owner, = bus.call_sync("org.freedesktop.DBus","/org/freedesktop/DBus",
        "org.freedesktop.DBus","GetConnectionUnixProcessID",GLib.Variant("(s)",(service,)),
        None,0,3000,None).unpack()
    cmd = Path(f"/proc/{owner}/cmdline").read_bytes().split(b"\0")
    if b"--headless" not in cmd or display.encode() not in cmd:
        raise RuntimeError("Unexpected Mutter session")

    def call(path, iface, method, signature="()", *args):
        return bus.call_sync(service,path,iface,method,GLib.Variant(signature,args),
                             None,0,3000,None).unpack()

    session, = call("/org/gnome/Mutter/RemoteDesktop", service, "CreateSession")

    def send(method, signature="()", *args):
        return call(session,service+".Session",method,signature,*args)

    def key(code, down):
        send("NotifyKeyboardKeycode","(ub)",code,down)

    def press(code):
        key(code,True)
        key(code,False)

    def move(dx,dy):
        send("NotifyPointerMotionRelative","(dd)",dx,dy)

    def button(down):
        send("NotifyPointerButton","(ib)",272,down)

    send("Start")
    try:
        # Create virtual devices before the client binds its seat.
        press(42)
        move(-3000,-3000)
        time.sleep(.15)
        with tempfile.TemporaryDirectory(dir="build") as tmp:
            log=Path(tmp)/"client.log"
            with log.open("wb") as out:
                proc=sp.Popen([exe], env=dict(os.environ,WAYLAND_DEBUG="client"),stderr=out)
            try:
                def trace():
                    s=log.read_text(errors="replace")
                    if proc.poll() is not None:
                        raise AssertionError(f"Zero exited {proc.returncode}\n{s[-900:]}")
                    return s

                def wait(pattern,mark=0):
                    until=time.monotonic()+3
                    while time.monotonic()<until:
                        s=trace()[mark:]
                        if match:=re.search(pattern,s):
                            return match
                        time.sleep(.015)
                    raise AssertionError(f"Waiting for {pattern}\n{trace()[-1200:]}")

                buffers=r'create_buffer\(wl_buffer@\d+, 0, (\d+), (\d+),'
                commit=r'wl_surface@\d+\.commit\('
                wait(buffers)
                wait(r'wl_keyboard@\d+\.enter')
                time.sleep(.15)

                def size():
                    return tuple(map(int,re.findall(buffers,trace())[-1]))

                def point(x,y):
                    # Absolute position relative to the window, even if Mutter moved it.
                    move(-3000,-3000)
                    time.sleep(.04)
                    mark=len(trace())
                    move(800,550)
                    pos=wait(r'wl_pointer@\d+\.enter, \(\d+, wl_surface@\d+, ([\d.]+), ([\d.]+)',mark)
                    move(x-float(pos[1]),y-float(pos[2]))
                    time.sleep(.065)

                def click(x,y):
                    point(x,y)
                    mark=len(trace())
                    button(True)
                    button(False)
                    wait(r'wl_pointer@\d+\.button, .*272, 1',mark)
                    time.sleep(.09)
                    return mark

                if minimize:
                    w,h=size()
                    point(230,26)
                    mark=len(trace())
                    button(True)
                    try:
                        wait(r'xdg_toplevel@\d+\.move\(',mark)
                        move(16,12)
                        time.sleep(.08)
                    finally:
                        button(False)
                    time.sleep(.18)
                    mark=click(w-104,27)
                    wait(r'xdg_toplevel@\d+\.set_minimized\(',mark)
                    wait(r'wl_keyboard@\d+\.leave',mark)
                    time.sleep(.35)
                    print("OK · mover y minimizar en Mutter")
                    return

                def tab(n):
                    mark=len(trace())
                    key(29,True)
                    time.sleep(.03)
                    press(n+1)
                    key(29,False)
                    event=wait(rf'wl_keyboard@\d+\.key, \(\d+, \d+, {n+1}, 1\)',mark)
                    wait(commit,mark+event.end())
                    time.sleep(.12)

                def drag(dx,dy):
                    w,h=size()
                    point(w-2 if dx else w//2,h-2 if dy else h//2)
                    mark=len(trace())
                    button(True)
                    wait(r'xdg_toplevel@\d+\.resize\(',mark)
                    try:
                        for _ in range(35):
                            move(dx,dy)
                            time.sleep(.008)
                    finally:
                        button(False)
                    time.sleep(.2)
                    after=size()
                    changes=len(re.findall(buffers,trace()[mark:]))
                    assert changes>=3 and (after[0]-w)*dx+(after[1]-h)*dy>0,(w,h,after,changes)
                    print(f"{w} × {h} → {after[0]} × {after[1]} · {changes} búferes",flush=True)

                drag(-12,-10)
                drag(13,10)
                tab(2)
                drag(-8,0)
                tab(3)
                drag(0,-7)
                tab(1)
                press(57)  # pause
                time.sleep(.1)
                drag(7,5)
                press(57)
                time.sleep(.1)
                restored=size()
                for target in [(1600,1100), restored]:
                    w,h=size()
                    point(w-67,27)
                    mark=len(trace())
                    button(True)
                    button(False)
                    wait(buffers,mark)
                    time.sleep(.2)
                    assert size()==target,(size(),target)
                mark=len(trace())
                time.sleep(.4)
                assert len(re.findall(commit,trace()[mark:]))>=2, "Animation stalled"
                w,h=size()
                # Persist options in the private profile, then restore defaults.
                prefs=config/"mission-center-zero/settings"
                click(w-178,27)
                for i in range(5):
                    click(w-290,114+37*i)
                    assert prefs.read_text().startswith(f"@refresh {i} on")
                click(w-192,316)
                assert prefs.read_text().startswith("@refresh 4 off")
                click(w-192,316)
                click(w-290,151)
                assert prefs.read_text().startswith("@refresh 1 on")
                press(1)
                time.sleep(.1)
                click(261,81)
                click(214,139)
                # Keyboard input in the color chooser.
                for code in [2,3,4,30,48,46,28]:
                    press(code)
                    time.sleep(.04)
                assert "cpu show 123abc" in prefs.read_text()
                click(261,81)
                for x in [w//2+5,w//2+140]:
                    click(x,27)
                    click(w-145,92)
                    for code in [31,21,31,14,1]:
                        press(code)
                        time.sleep(.04)
                click(w//2-134,27)
                point(w-30,27)
                button(True)
                button(False)
                assert proc.wait(3)==0
                prefs.unlink()
                prefs.parent.rmdir()
                print("OK · tres vistas, pausa, maximizar, restaurar, animación y cierre")
            finally:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()
    finally:
        send("Stop")
        time.sleep(.15)


if __name__=="__main__":
    exe=sys.argv[1] if len(sys.argv)>1 else "target/release/mission-center-zero"
    test_window(exe)
    test_window(exe, minimize=True)
