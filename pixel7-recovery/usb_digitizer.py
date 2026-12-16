import ctypes as c
import sys
import time

usb = c.CDLL('/opt/homebrew/lib/libusb-1.0.dylib')
usb.libusb_init.argtypes = [c.POINTER(c.c_void_p)]
usb.libusb_exit.argtypes = [c.c_void_p]
usb.libusb_open_device_with_vid_pid.argtypes = [c.c_void_p, c.c_uint16, c.c_uint16]
usb.libusb_open_device_with_vid_pid.restype = c.c_void_p
usb.libusb_close.argtypes = [c.c_void_p]
usb.libusb_control_transfer.argtypes = [
    c.c_void_p, c.c_uint8, c.c_uint8, c.c_uint16, c.c_uint16, c.c_void_p,
    c.c_uint16, c.c_uint,
]
keys = {
    'Space': 0x2C, 'Tab': 0x2B, 'Enter': 0x28, 'Escape': 0x29, 'Backspace': 0x2A,
    'PrintScreen': 0x46, 'Left': 0x50, 'Right': 0x4F, 'Down': 0x51, 'Up': 0x52, 'TalkBack': 0x17, 'Settings': 0x0C, 'Find': 0x09,
}
keys.update({str(n): 0x1D + n for n in range(1, 10)})
keys['0'] = 0x27
keys.update({letter: 4 + offset for offset, letter in enumerate('abcdefghijklmnopqrstuvwxyz')})
modifiers = {'TalkBack': 12, 'Settings': 8, 'Find': 1}

context = c.c_void_p()
if usb.libusb_init(c.byref(context)) < 0:
    raise SystemExit('Could not initialize USB')

phone = usb.libusb_open_device_with_vid_pid(context, 0x18D1, 0x4EE7)
if not phone:
    usb.libusb_exit(context)
    raise SystemExit('Pixel USB endpoint unavailable')

keyboard_id = 44
descriptor = bytes.fromhex(
    '05 0D 09 04 A1 01 85 01 09 22 A1 02 '
    '09 42 15 00 25 01 75 01 95 01 81 02 75 07 95 01 81 03 '
    '09 51 15 00 25 7F 75 08 95 01 81 02 '
    '05 01 09 30 09 31 16 00 00 26 FF 7F 75 10 95 02 81 02 C0 '
    '05 0D 09 54 15 00 25 01 75 08 95 01 81 02 C0'
)

def send(request, index=0, payload=b''):
    buffer = c.create_string_buffer(payload) if payload else None
    status = usb.libusb_control_transfer(
        phone, 0x40, request, keyboard_id, index, buffer, len(payload), 2000
    )
    if status != len(payload):
        raise OSError(f'USB keyboard request {request} returned {status}')

try:
    send(54, len(descriptor))
    try:
        for offset in range(0, len(descriptor), 64):
            send(56, index=offset, payload=descriptor[offset:offset+64])
        time.sleep(0.8)
        def sample(down, x, y):
            position = b''.join(round(value * 32767).to_bytes(2, 'little') for value in (x, y))
            send(57, payload=bytes([1, down, 1]) + position + bytes([1]))

        def tap(x, y):
            sample(1, x, y)
            time.sleep(0.10)
            sample(0, x, y)

        def swipe_up():
            for n in range(25):
                sample(1, 0.46, 0.85 - n * 0.026)
                time.sleep(0.016)
            sample(0, 0.46, 0.226)

        for action in sys.argv[1:]:
            if action == 'shade':
                for _ in range(2):
                    for step in range(25):
                        sample(1, 0.47, 0.012 + step * 0.028)
                        time.sleep(0.016)
                    sample(0, 0.47, 0.684)
                    time.sleep(0.7)
            elif action == 'unlock-swipe':
                swipe_up()
                time.sleep(0.7)
            elif action == 'scroll':
                for _ in range(4):
                    swipe_up()
                    time.sleep(0.55)
            else:
                tap(*(float(value) for value in action.split(',')))
                time.sleep(0.95)
        print('Sent the Settings navigation gestures')
    finally:
        send(55)
finally:
    usb.libusb_close(phone)
    usb.libusb_exit(context)
