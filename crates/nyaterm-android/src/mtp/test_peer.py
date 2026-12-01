#!/usr/bin/env python3
"""Deterministic, device-free MTP peer; compiled into test support only."""
import json
import pathlib
import select
import struct
import sys
import time

root = pathlib.Path(__file__).parent
(root / 'pid').write_text(str(__import__('os').getpid()))

def receive():
    size = sys.stdin.buffer.read(4)
    if not size:
        raise EOFError
    return json.loads(sys.stdin.buffer.read(struct.unpack('<I', size)[0]))

def send(value):
    data = json.dumps(value).encode()
    sys.stdout.buffer.write(struct.pack('<I', len(data)) + data)
    sys.stdout.buffer.flush()

def entry(key):
    item = objects[key]
    return dict(id=dict(storage='s', object=key), name=item['name'], directory=item['directory'],
                size=None if item['directory'] else len(item['data']), modified=1)

objects = {'root': dict(name='Storage', directory=True, parent=None),
           'file': dict(name='original', directory=False, parent='root', data=b'abc'),
           'large': dict(name='large', directory=False, parent='root', data=b'x' * (3 * 65536))}
mode = 'fixture'
while True:
    try:
        request = receive()
    except EOFError:
        break
    kind = request if isinstance(request, str) else next(iter(request))
    args = {} if isinstance(request, str) else request[kind]
    if kind == 'Hello':
        send({'Hello': args})
        continue
    if kind == 'Open':
        mode = args['device']
    elif kind == 'Discover':
        send({'Device': dict(id='fixture', name='Fixture')})
    elif kind == 'List':
        if mode == 'oversized':
            sys.stdout.buffer.write(struct.pack('<I', 1048577)); sys.stdout.buffer.flush(); break
        if mode == 'truncated':
            sys.stdout.buffer.write(struct.pack('<I', 100) + b'{'); sys.stdout.buffer.flush(); break
        parent = args['parent']['object'] if args['parent'] else None
        for key, value in objects.items():
            if value['parent'] == parent:
                send({'Entry': entry(key)})
    elif kind == 'Stat':
        key = args['id']['object']
        if key not in objects:
            send({'Error': 'NotFound'}); break
        send({'Entry': entry(key)})
    elif kind == 'CreateDirectory' or kind == 'Upload':
        parent = args['parent']['object']
        if any(v['parent'] == parent and v['name'] == args['name'] for v in objects.values()):
            send({'Error': 'AlreadyExists'}); break
        key = 'new' + str(len(objects))
        item = dict(parent=parent, name=args['name'], directory=kind == 'CreateDirectory')
        if kind == 'Upload':
            send('Ready')
            data = bytearray()
            while len(data) < args['size']:
                packet = receive()
                if packet == 'Cancel':
                    (root / 'cancelled').touch(); send({'Error': 'TransferFailed'}); sys.exit(0)
                data.extend(packet['Data'])
                send('Ready')
            if receive() != 'Finish':
                send({'Error': 'TransferFailed'}); break
            item['data'] = bytes(data)
        objects[key] = item
        send({'Entry': entry(key)})
    elif kind == 'Download':
        key = args['id']['object']
        send({'Entry': entry(key)})
        if mode == 'hang':
            (root / 'downloading').touch()
            time.sleep(60)
        data = objects[key]['data']
        for offset in range(0, len(data), 65536):
            send({'Data': list(data[offset:offset + 65536])})
            if select.select([sys.stdin.buffer], [], [], 0.01)[0]:
                if receive() == 'Cancel':
                    (root / 'cancelled').touch(); send({'Error': 'TransferFailed'}); sys.exit(0)
    elif kind in ('Cancel', 'Close'):
        if kind == 'Cancel':
            (root / 'cancelled').touch()
        send('Done'); break
    else:
        send({'Error': 'InvalidData'}); break
    send('Done')
