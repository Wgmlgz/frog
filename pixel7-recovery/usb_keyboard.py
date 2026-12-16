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
keys['Previous'] = keys['Tab']
keys['SpeakNextAlt'] = keys['Right']
keys['SpeakNextMeta'] = keys['Right']
modifiers = {'SpeakNextAlt': 4, 'SpeakNextMeta': 8, 'Previous': 2, 'TalkBack': 12, 'Settings': 8, 'Find': 1}

context = c.c_void_p()
if usb.libusb_init(c.byref(context)) < 0:
    raise SystemExit('Could not initialize USB')

phone = usb.libusb_open_device_with_vid_pid(context, 0x18D1, 0x4EE7)
if not phone:
    usb.libusb_exit(context)
    raise SystemExit('Pixel USB endpoint unavailable')

keyboard_id = 43
descriptor = bytes.fromhex(
    '05 01 09 06 A1 01 85 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02'
    '95 01 75 08 81 01 95 06 75 08 15 00 25 65 05 07 19 00 29 65 81 00 C0 '
    '05 01 09 80 A1 01 85 02 09 82 09 83 15 00 25 01 75 01 95 02 81 02 75 06 95 01 81 01 C0'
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
        send(56, payload=descriptor)
        time.sleep(0.8)
        for key in sys.argv[1:]:
            if key == 'Pause':
                time.sleep(0.65)
                continue
            if key in ('Wake', 'Sleep'):
                send(57, payload=bytes([2, 2 if key == 'Wake' else 1]))
                time.sleep(0.10)
                send(57, payload=bytes([2, 0]))
                time.sleep(1.0)
                continue
            send(57, payload=bytes([1, modifiers.get(key, 0), 0, keys[key], 0, 0, 0, 0, 0]))
            time.sleep(0.10)
            send(57, payload=bytes([1]) + bytes(8))
            time.sleep(0.20)
        print('Pixel USB endpoint accepted the keys')
    finally:
        send(55)
finally:
    usb.libusb_close(phone)
    usb.libusb_exit(context)
