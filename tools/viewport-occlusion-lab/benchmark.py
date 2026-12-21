"""Opt-in OpenGL depth/ID and conservative occlusion experiment, not desktop FPS."""
# SPDX-License-Identifier: MIT OR Apache-2.0
import argparse
import ctypes as c
import hashlib
import json
import math
import platform
import statistics
import struct
import sys
import time
from pathlib import Path

W = H = 256
BLOCK = 2048
U, I, F, P = c.c_uint, c.c_int, c.c_float, c.c_void_p
G = E = None


def bind(lib, name, result, *args):
    f = getattr(lib, name)
    f.restype, f.argtypes = result, args
    return f


def gl(name, *args, result=None):
    name = 'gl' + name
    try:
        return bind(G, name, result, *args)
    except AttributeError:
        if sys.platform != 'win32':
            raise
        return wgl_proc(name, result, *args)


def wgl_proc(name, result, *args):
    address = bind(G, 'wglGetProcAddress', P, c.c_char_p)(name.encode())
    if address in (None, 1, 2, 3, P(-1).value):
        raise RuntimeError(f'OpenGL entry point unavailable: {name}')
    return c.WINFUNCTYPE(result, *args)(address)


def init_windows():
    # Opt-in WGL on the Windows desktop, no third-party package or driver install.
    global G
    G = c.WinDLL('opengl32.dll', use_last_error=True)
    user = c.WinDLL('user32.dll', use_last_error=True)
    gdi = c.WinDLL('gdi32.dll', use_last_error=True)
    get_dc = bind(user, 'GetDC', P, P)
    release_dc = bind(user, 'ReleaseDC', I, P, P)
    destroy = bind(user, 'DestroyWindow', I, P)
    make_current = bind(G, 'wglMakeCurrent', I, P, P)
    delete = bind(G, 'wglDeleteContext', I, P)

    class PFD(c.Structure):
        _fields_ = [('size', c.c_uint16), ('version', c.c_uint16), ('flags', U)] + [
            (name, c.c_ubyte) for name in ('pixel_type', 'color_bits', 'red_bits', 'red_shift',
            'green_bits', 'green_shift', 'blue_bits', 'blue_shift', 'alpha_bits', 'alpha_shift',
            'accum_bits', 'accum_red', 'accum_green', 'accum_blue', 'accum_alpha', 'depth_bits',
            'stencil_bits', 'aux_buffers', 'layer_type', 'reserved')] + [
            ('layer_mask', U), ('visible_mask', U), ('damage_mask', U)]

    hwnd = dc = legacy = modern = None
    try:
        hwnd = bind(user, 'CreateWindowExW', P, U, c.c_wchar_p, c.c_wchar_p, U,
                    I, I, I, I, P, P, P, P)(0, 'STATIC', 'NODES occlusion lab', 0x80000000,
                    0, 0, 1, 1, None, None, None, None)
        assert hwnd, 'hidden WGL window unavailable'
        dc = get_dc(hwnd)
        assert dc
        pfd = PFD()
        assert c.sizeof(pfd) == 40
        pfd.size, pfd.version, pfd.flags = c.sizeof(pfd), 1, 0x24
        pfd.color_bits, pfd.depth_bits = 32, 24
        fmt = bind(gdi, 'ChoosePixelFormat', I, P, P)(dc, c.byref(pfd))
        assert fmt and bind(gdi, 'SetPixelFormat', I, P, I, P)(dc, fmt, c.byref(pfd))
        legacy = bind(G, 'wglCreateContext', P, P)(dc)
        assert legacy and make_current(dc, legacy), 'legacy WGL context unavailable'
        create = wgl_proc('wglCreateContextAttribsARB', P, P, P, P)
        modern = create(dc, None, (I*7)(0x2091, 3, 0x2092, 3, 0x9126, 1, 0))
        assert modern and make_current(dc, modern), 'OpenGL 3.3 core context unavailable'
        delete(legacy)
        legacy = None
    except BaseException:
        make_current(None, None)
        for ctx in (modern, legacy):
            if ctx:
                delete(ctx)
        if dc:
            release_dc(hwnd, dc)
        if hwnd:
            destroy(hwnd)
        raise

    def cleanup():
        make_current(None, None)
        delete(modern)
        release_dc(hwnd, dc)
        destroy(hwnd)

    return cleanup


def init():
    global G, E
    E, G = c.CDLL('libEGL.so.1'), c.CDLL('libGL.so.1')
    a = lambda *v: (I * len(v))(*v)
    d = bind(E, 'eglGetPlatformDisplay', P, U, P, P)(0x31DD, None, None)
    assert d and bind(E, 'eglInitialize', U, P, P, P)(d, None, None)
    assert bind(E, 'eglBindAPI', U, U)(0x30A2)
    cfg, n = P(), I()
    assert bind(E, 'eglChooseConfig', U, P, P, P, I, P)(
        d, a(0x3033, 1, 0x3040, 8, 0x3038), c.byref(cfg), 1, c.byref(n)) and n.value == 1
    s = bind(E, 'eglCreatePbufferSurface', P, P, P, P)(
        d, cfg, a(0x3057, 1, 0x3056, 1, 0x3038))
    ctx = bind(E, 'eglCreateContext', P, P, P, P, P)(
        d, cfg, None, a(0x3098, 3, 0x30FB, 3, 0x30FD, 1, 0x3038))
    assert s and ctx and bind(E, 'eglMakeCurrent', U, P, P, P, P)(d, s, s, ctx)
    return d, s, ctx


def close(d, s, ctx):
    bind(E, 'eglMakeCurrent', U, P, P, P, P)(d, None, None, None)
    bind(E, 'eglDestroyContext', U, P, P)(d, ctx)
    bind(E, 'eglDestroySurface', U, P, P)(d, s)
    bind(E, 'eglTerminate', U, P)(d)


def check():
    error = gl('GetError', result=U)()
    if error:
        raise RuntimeError(f'GL error {error:#x}')


def gen(kind):
    value = U()
    gl('Gen' + kind, I, P)(1, c.byref(value))
    return value


def shader(kind, source):
    s = gl('CreateShader', U, result=U)(kind)
    source = c.c_char_p(source.encode())
    gl('ShaderSource', U, I, P, P)(s, 1, c.byref(source), None)
    gl('CompileShader', U)(s)
    status = I()
    gl('GetShaderiv', U, U, P)(s, 0x8B81, c.byref(status))
    if not status.value:
        log = c.create_string_buffer(8192)
        gl('GetShaderInfoLog', U, I, P, P)(s, len(log), None, log)
        raise RuntimeError(log.value.decode())
    return s


def setup():
    vs = shader(0x8B31, '''#version 330 core
layout(location=0) in vec4 clip;
layout(location=1) in uint id;
flat out uint owner;
void main(){gl_Position=clip; owner=id;}
''')
    fs = shader(0x8B30, '''#version 330 core
flat in uint owner;
layout(location=0) out vec4 rgba;
layout(location=1) out uint pick;
void main(){rgba=vec4(float(owner%251u)/255.,float((owner*7u)%253u)/255.,0.5,1.);pick=owner;}
''')
    p = gl('CreateProgram', result=U)()
    for s in (vs, fs):
        gl('AttachShader', U, U)(p, s)
    gl('LinkProgram', U)(p)
    status = I()
    gl('GetProgramiv', U, U, P)(p, 0x8B82, c.byref(status))
    assert status.value
    gl('UseProgram', U)(p)
    fb = gen('Framebuffers')
    gl('BindFramebuffer', U, U)(0x8D40, fb)
    for i, (internal, fmt, typ) in enumerate(((0x8058, 0x1908, 0x1401), (0x8236, 0x8D94, 0x1405))):
        t = gen('Textures')
        gl('BindTexture', U, U)(0x0DE1, t)
        gl('TexImage2D', U, I, I, I, I, I, U, U, P)(0x0DE1, 0, internal, W, H, 0, fmt, typ, None)
        gl('FramebufferTexture2D', U, U, U, U, I)(0x8D40, 0x8CE0+i, 0x0DE1, t, 0)
    depth = gen('Renderbuffers')
    gl('BindRenderbuffer', U, U)(0x8D41, depth)
    gl('RenderbufferStorage', U, U, I, I)(0x8D41, 0x8CAC, W, H)
    gl('FramebufferRenderbuffer', U, U, U, U)(0x8D40, 0x8D00, 0x8D41, depth)
    gl('DrawBuffers', I, P)(2, (U*2)(0x8CE0, 0x8CE1))
    assert gl('CheckFramebufferStatus', U, result=U)(0x8D40) == 0x8CD5
    gl('Viewport', I, I, I, I)(0, 0, W, H)
    gl('Enable', U)(0x0B71)
    gl('Disable', U)(0x0BD0)
    gl('DepthFunc', U)(0x0201)  # LESS, first equal-depth owner wins
    check()


def f32(v):
    return struct.unpack('=f', struct.pack('=f', v))[0]


def rect(x0, y0, x1, y1, z, w=1.):
    return tuple(tuple(f32(v) for v in (x*w, y*w, z*w, w))
                 for x, y in ((x0, y0), (x1, y0), (x1, y1), (x0, y0), (x1, y1), (x0, y1)))


def classify(vertices, mode='opaque'):
    """Conservative clip-space block bounds; uncertain and special passes draw."""
    if not vertices or not all(math.isfinite(v) for p in vertices for v in p):
        return False, None
    if mode != 'opaque':
        return False, None  # selection/transparent/edge/section never use this pass
    # For linear clip coordinates, a whole block strictly outside one plane cannot cover a pixel.
    # Margin includes rounding; touching/crossing an eye or clip plane is not an occlusion candidate.
    if any(all(sign*p[axis] > p[3] + 1e-5*max(1., abs(p[3]), abs(p[axis]))
               for p in vertices) for axis in range(3) for sign in (-1, 1)):
        return True, None
    if any(p[3] <= 1e-5 for p in vertices):
        return False, None
    ndc = [tuple(p[i]/p[3] for i in range(3)) for p in vertices]
    if any(abs(p[2]) >= .999 for p in ndc):
        return False, None
    x0 = max(-1., min(p[0] for p in ndc)-4/W)
    x1 = min(1., max(p[0] for p in ndc)+4/W)
    y0 = max(-1., min(p[1] for p in ndc)-4/H)
    y1 = min(1., max(p[1] for p in ndc)+4/H)
    z = min(p[2] for p in ndc)-.0001
    if not (-1. < z < 1. and x0 < x1 and y0 < y1):
        return False, None
    return False, rect(x0, y0, x1, y1, z)


def self_test():
    assert classify(rect(1.1, 0., 1.2, .1, .2)) == (True, None)
    assert classify(rect(.99, 0., 1.1, .1, .2))[1] is not None
    assert classify(rect(-.1, -.1, .1, .1, .2, 3.))[1] is not None
    crossing = ((0., 0., 0., -1.), (0., 0., 0., 1.), (.1, .2, .3, 1.))
    assert classify(crossing) == (False, None)
    assert classify(rect(-.1, -.1, .1, .1, -.99999)) == (False, None)
    assert classify(((math.nan, 0., 0., 1.),)) == (False, None)
    for mode in ('transparent', 'wire', 'hidden_line', 'section', 'region_pick', 'selected'):
        assert classify(rect(2., 2., 3., 3., 0.), mode) == (False, None)


def scene(n, sparse):
    # Each record stores representative vertices of repeated triangles; no per-triangle Python work.
    records = [(rect(-.8, -.8, .8, .8, -.5), 1, 1, 'opaque'),
               (rect(-.1, -.1, .1, .1, .3, 2.), 2, 1, 'opaque'),
               (rect(-.1, -.1, .1, .1, -.7), 3, 1, 'opaque'),
               (rect(-.1, -.1, .1, .1, -.7), 4, 1, 'opaque'),
               (rect(.79, -.1, 1.1, .1, .3), 5, 1, 'opaque'),
               (rect(-.85, -.1, -.79, .1, .3), 6, 1, 'selected'),
               (rect(-.7, .6, -.6, .7, -.8), 0, 1, 'opaque'),
               (rect(-.405, -.405, -.400, -.400, -.9), 7, 1, 'opaque')]
    left, i = n-16, 8
    while left:
        count = min(BLOCK, left)
        k = i % 10
        if sparse and k < 4:
            x, y, z = 1.5, .3, .4
        elif sparse and k < 9:
            x, y, z = -.5+(i%20)*.045, .3, .4
        else:
            x, y, z = -.9+(i%50)*.036, .87, -.3
        records.append((rect(x, y, x+.015, y+.015, z, 1.+(i%3)), i, count//2, 'opaque'))
        left -= count
        i += 1
    return records


def upload(records):
    vao, buf = gen('VertexArrays'), gen('Buffers')
    gl('BindVertexArray', U)(vao)
    gl('BindBuffer', U, U)(0x8892, buf)
    data, batches, proxies = bytearray(), [], []
    for vertices, owner, repeat, mode in records:
        first = len(data)//20
        data.extend(b''.join(struct.pack('=4fI', *p, owner) for p in vertices)*repeat)
        outside, proxy = classify(vertices, mode)
        batches.append((first, len(vertices)*repeat, outside, proxy))
    for _, _, _, proxy in batches:
        proxies.append(len(data)//20 if proxy is not None else None)
        if proxy is not None:
            data.extend(b''.join(struct.pack('=4fI', *p, 0) for p in proxy))
    view = (c.c_char*len(data)).from_buffer(data)
    gl('BufferData', U, c.c_ssize_t, P, U)(0x8892, len(data), view, 0x88E4)
    for i in (0, 1):
        gl('EnableVertexAttribArray', U)(i)
    gl('VertexAttribPointer', U, I, U, c.c_ubyte, I, P)(0, 4, 0x1406, 0, 20, None)
    gl('VertexAttribIPointer', U, I, U, I, P)(1, 1, 0x1405, 20, 16)
    check()
    return vao, buf, batches, proxies, len(data)


def run(batches, proxies, mode):
    clear_f, clear_u = gl('ClearBufferfv', U, I, P), gl('ClearBufferuiv', U, I, P)
    draw = gl('DrawArrays', U, I, I)
    begin, end = gl('BeginQuery', U, U), gl('EndQuery', U)
    get = gl('GetQueryObjectuiv', U, U, P)
    color, depth = gl('ColorMask', *([c.c_ubyte]*4)), gl('DepthMask', c.c_ubyte)
    depth_func, finish = gl('DepthFunc', U), gl('Finish')
    visible = U()
    query_ids = (U*len(batches))()
    gl('GenQueries', I, P)(len(batches), query_ids)
    conditional_begin, conditional_end = gl('BeginConditionalRender', U, U), gl('EndConditionalRender')
    pending = []
    timer, elapsed = gen('Queries'), c.c_uint64()
    begin(0x88BF, timer)  # TIME_ELAPSED, device clock (software on llvmpipe)
    clear_f(0x1800, 0, (F*4)(0, 0, 0, 0))
    clear_u(0x1800, 1, (U*4)(0, 0, 0, 0))
    clear_f(0x1801, 0, (F*1)(1))
    counts = dict(draws=0, geometry_commands=0, triangles=0, frustum=0, occluded=0, queries=0, proxy_triangles=0)
    for index, ((first, length, outside, _), proxy) in enumerate(zip(batches, proxies)):
        if mode != 'baseline' and outside:
            counts['frustum'] += length//3
            continue
        if mode in ('occlusion', 'conditional') and proxy is not None and length >= 192:
            q = query_ids[index]
            # Same-frame depth only, no stale visibility. Disable writes to both attachments and depth.
            color(0, 0, 0, 0)
            depth(0)
            depth_func(0x0203)  # LEQUAL: equality conservatively remains a candidate
            begin(0x8C2F, q)  # ANY_SAMPLES_PASSED
            draw(4, proxy, 6)
            end(0x8C2F)
            if mode == 'occlusion':
                get(q, 0x8866, c.byref(visible))  # blocking, intentionally measured
            depth_func(0x0201)
            depth(1)
            color(1, 1, 1, 1)
            counts['queries'] += 1
            counts['proxy_triangles'] += 2
            if mode == 'conditional':
                conditional_begin(q, 0x8E13)  # QUERY_WAIT: driver/GPU waits, not per-block CPU readback
                draw(4, first, length)
                conditional_end()
                counts['geometry_commands'] += 1
                pending.append((q, length//3))
                continue
            if visible.value == 0:
                counts['occluded'] += length//3
                continue
        draw(4, first, length)
        counts['draws'] += 1
        counts['geometry_commands'] += 1
        counts['triangles'] += length//3
    end(0x88BF)
    finish()
    gl('GetQueryObjectui64v', U, U, P)(timer, 0x8866, c.byref(elapsed))
    # Read conditional decisions only after completion, for accounting; never for per-block submission.
    for q, triangles in pending:
        get(q, 0x8866, c.byref(visible))
        if visible.value:
            counts['draws'] += 1
            counts['triangles'] += triangles
        else:
            counts['occluded'] += triangles
    gl('DeleteQueries', I, P)(len(batches), query_ids)
    gl('DeleteQueries', I, P)(1, c.byref(timer))
    check()
    return counts, elapsed.value/1e6


def readback():
    output = []
    for attachment, fmt, typ in ((0, 0x1908, 0x1401), (1, 0x8D94, 0x1405), (None, 0x1902, 0x1406)):
        if attachment is not None:
            gl('ReadBuffer', U)(0x8CE0+attachment)
        b = c.create_string_buffer(W*H*4)
        gl('ReadPixels', I, I, I, I, U, U, P)(0, 0, W, H, fmt, typ, b)
        output.append(b.raw)
    check()
    return output


def owner_at(images, x, y):
    px, py = int((x+1)*W/2), int((y+1)*H/2)
    return struct.unpack_from('=I', images[1], 4*(py*W+px))[0]


def fixture(images, output, name):
    for x, y, expected in ((0., 0., 3), (.82, 0., 5), (-.83, 0., 6), (-.65, .65, 0), (.95, -.95, 0), (-.402, -.402, 7)):
        assert owner_at(images, x, y) == expected, (x, y, expected)
    # Owner 0 can mean opaque unpickable geometry or background; alpha distinguishes them.
    for x, y, expected in ((-.65, .65, 255), (.95, -.95, 0)):
        px, py = int((x+1)*W/2), int((y+1)*H/2)
        assert images[0][4*(py*W+px)+3] == expected
    if output:
        # PPM fixture from real rendered RGB. Full RGBA/ID/depth are separately hashed.
        output.mkdir(parents=True, exist_ok=True)
        rgb = bytes(v for i, v in enumerate(images[0]) if i%4 != 3)
        (output/(name+'.ppm')).write_bytes(f'P6\n{W} {H}\n255\n'.encode()+b''.join(
            rgb[y*W*3:(y+1)*W*3] for y in reversed(range(H))))
    return [hashlib.sha256(b).hexdigest() for b in images]


def edge_cases():
    # Hole between two opaque occluders: a partly visible block must survive.
    # Long repeated blocks trigger real queries, unlike the small sample probes.
    records = [(rect(-.9, -.9, -.1, .9, -.5), 1, 1, 'opaque'),
               (rect(.1, -.9, .9, .9, -.5), 2, 1, 'opaque'),
               (rect(-.8, -.4, -.6, -.2, .5), 3, 64, 'opaque'),
               (rect(-.2, -.2, .2, .2, .5), 4, 64, 'opaque'),
               (rect(-.8, .2, -.6, .4, -.5), 5, 64, 'opaque'),
               (rect(.6, -.4, .8, -.2, -.6), 6, 64, 'opaque'),
               (rect(.85, .2, 1.1, .4, .5), 7, 64, 'opaque'),
               (rect(-.8, -.4, -.6, -.2, .5), 8, 64, 'selected'),
               (rect(-.4, -.4, -.3, -.3, -.99999), 9, 64, 'opaque')]
    vao, buf, batches, proxies, _ = upload(records)
    run(batches, proxies, 'baseline')
    a = readback()
    for mode in ('occlusion', 'conditional'):
        counts, _ = run(batches, proxies, mode)
        assert a == readback(), 'edge/clip/equality fixture changed'
        assert counts['occluded'] == 128 and counts['queries'] == 5, counts
    for x, y, expected in ((-.7, -.3, 1), (0., 0., 4), (-.7, .3, 1),
                           (.7, -.3, 6), (.95, .3, 7), (-.35, -.35, 9)):
        assert owner_at(a, x, y) == expected, (x, y, expected)
    gl('DeleteVertexArrays', I, P)(1, c.byref(vao))
    gl('DeleteBuffers', I, P)(1, c.byref(buf))
    return counts


def benchmark(n, sparse, samples, output):
    vao, buf, batches, proxies, payload = upload(scene(n, sparse))
    modes = ('baseline', 'frustum', 'occlusion', 'conditional')
    times = {m: [] for m in modes}
    counts = {}
    device_ms = {m: [] for m in modes}
    reference = None
    for m in modes:
        counts[m], _ = run(batches, proxies, m)
        images = readback()
        if reference is None:
            reference = images
        else:
            assert images == reference, (n, sparse, m, 'RGBA/ID/depth mismatch')
        assert counts[m]['triangles']+counts[m]['frustum']+counts[m]['occluded'] == n
    for i in range(samples):
        for m in modes[i%len(modes):]+modes[:i%len(modes)]:
            start = time.perf_counter()
            _, elapsed = run(batches, proxies, m)
            device_ms[m].append(elapsed)
            times[m].append((time.perf_counter()-start)*1000)
    name = f'{n}-'+('sparse' if sparse else 'visible')
    hashes = fixture(reference, output, name)
    gl('DeleteVertexArrays', I, P)(1, c.byref(vao))
    gl('DeleteBuffers', I, P)(1, c.byref(buf))
    return dict(triangles=n, sparse=sparse, payload_bytes=payload, rgba_id_depth_sha256=hashes,
                exact_equal=True, modes={m: dict(**counts[m], ms=times[m], device_ms=device_ms[m], p50=statistics.median(times[m]),
                p95=sorted(times[m])[math.ceil(.95*len(times[m]))-1]) for m in modes})


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--self-test', action='store_true')
    p.add_argument('--quick', action='store_true')
    p.add_argument('--output', type=Path)
    args = p.parse_args()
    self_test()
    if args.self_test:
        print('clip bounds and conservative pass gating: PASS')
        return
    if sys.platform == 'win32':
        cleanup = init_windows()
    else:
        context = init()
        cleanup = lambda: close(*context)
    try:
        setup()
        get = gl('GetString', U, result=c.c_char_p)
        print(json.dumps(dict(renderer=get(0x1F01).decode(), vendor=get(0x1F00).decode(),
                              version=get(0x1F02).decode(), platform=platform.platform(),
                              resolution=[W,H], physical_vram_bytes=None)), flush=True)
        print(json.dumps(dict(edge_cases=edge_cases())), flush=True)
        for n in ((10000,) if args.quick else (10000, 100000, 1000000)):
            for sparse in (False, True):
                print(json.dumps(benchmark(n, sparse, 4 if args.quick else 12, args.output)), flush=True)
    finally:
        cleanup()


if __name__ == '__main__':
    main()
