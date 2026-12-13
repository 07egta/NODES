"""Opt-in, offscreen OpenGL instancing experiment; not the NODES viewport."""
# SPDX-License-Identifier: MIT OR Apache-2.0
import ctypes as c
import json
import math
import statistics
import struct
import time

W = H = 1024
U, I, F, P = c.c_uint, c.c_int, c.c_float, c.c_void_p
E, G = c.CDLL('libEGL.so.1'), c.CDLL('libGL.so.1')


def bind(lib, name, result, *args):
    f = getattr(lib, name)
    f.restype, f.argtypes = result, args
    return f


def init():
    attrs = lambda *v: (I * len(v))(*v)
    d = bind(E, 'eglGetPlatformDisplay', P, U, P, P)(0x31DD, None, None)
    assert d and bind(E, 'eglInitialize', U, P, P, P)(d, None, None)
    assert bind(E, 'eglBindAPI', U, U)(0x30A2)
    cfg, n = P(), I()
    assert bind(E, 'eglChooseConfig', U, P, P, P, I, P)(
        d, attrs(0x3033, 1, 0x3040, 8, 0x3038), c.byref(cfg), 1, c.byref(n)) and n.value == 1
    s = bind(E, 'eglCreatePbufferSurface', P, P, P, P)(
        d, cfg, attrs(0x3057, 1, 0x3056, 1, 0x3038))
    ctx = bind(E, 'eglCreateContext', P, P, P, P, P)(
        d, cfg, None, attrs(0x3098, 3, 0x30FB, 3, 0x30FD, 1, 0x3038))
    assert s and ctx and bind(E, 'eglMakeCurrent', U, P, P, P, P)(d, s, s, ctx)
    return d, s, ctx


def gl(name, *args, result=None):
    return bind(G, 'gl' + name, result, *args)


def check():
    error = gl('GetError', result=U)()
    if error:
        raise RuntimeError(f'GL error {error:#x}')


def gen(kind):
    v = U()
    gl('Gen' + kind, I, P)(1, c.byref(v))
    return v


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
layout(location=0) in vec2 p;
layout(location=1) in vec3 a;
layout(location=2) in vec3 b;
layout(location=3) in float z;
layout(location=4) in vec4 color;
layout(location=5) in uvec2 id;
flat out vec4 rgba;
flat out uvec2 owner;
void main(){ gl_Position=vec4(dot(a,vec3(p,1)),dot(b,vec3(p,1)),z,1);
rgba=color; owner=id; }
''')
    fs = shader(0x8B30, '''#version 330 core
flat in vec4 rgba;
flat in uvec2 owner;
layout(location=0) out vec4 out_color;
layout(location=1) out uvec2 out_id;
void main(){out_color=rgba; out_id=owner;}
''')
    program = gl('CreateProgram', result=U)()
    for s in (vs, fs):
        gl('AttachShader', U, U)(program, s)
    gl('LinkProgram', U)(program)
    status = I()
    gl('GetProgramiv', U, U, P)(program, 0x8B82, c.byref(status))
    assert status.value, 'program link failed'
    gl('UseProgram', U)(program)
    fb = gen('Framebuffers')
    gl('BindFramebuffer', U, U)(0x8D40, fb)
    for i, (internal, fmt, typ) in enumerate(((0x8058, 0x1908, 0x1401), (0x823C, 0x8228, 0x1405))):
        t = gen('Textures')
        gl('BindTexture', U, U)(0x0DE1, t)
        gl('TexImage2D', U, I, I, I, I, I, U, U, P)(0x0DE1, 0, internal, W, H, 0, fmt, typ, None)
        gl('FramebufferTexture2D', U, U, U, U, I)(0x8D40, 0x8CE0+i, 0x0DE1, t, 0)
    depth = gen('Renderbuffers')
    gl('BindRenderbuffer', U, U)(0x8D41, depth)
    gl('RenderbufferStorage', U, U, I, I)(0x8D41, 0x81A6, W, H)
    gl('FramebufferRenderbuffer', U, U, U, U)(0x8D40, 0x8D00, 0x8D41, depth)
    gl('DrawBuffers', I, P)(2, (U*2)(0x8CE0, 0x8CE1))
    assert gl('CheckFramebufferStatus', U, result=U)(0x8D40) == 0x8CD5
    gl('Viewport', I, I, I, I)(0, 0, W, H)
    gl('Enable', U)(0x0B71)  # depth test
    gl('Disable', U)(0x0BD0)  # dither
    check()


VERTS = [struct.pack('=2f', *v) for v in ((-1,-1),(1,-1),(1,1),(-1,-1),(1,1),(-1,1))]


def record(i, slot=None, z=0.0):
    slot = i if slot is None else slot
    x, y = 3*(slot%320)+2, 3*(slot//320)+2
    t = (i%7)*0.13
    a, b = math.cos(t)*1.8/W, math.sin(t)*1.8/W
    rgba = bytes((i%251, (i*7)%253, (i*13)%255, 255))
    uid = (0, 0) if i == 0 else (i, 0x12345678)
    data = struct.pack('=11f2I', a, -b, 2*(x+0.5)/W-1, b, a, 2*(y+0.5)/H-1, z,
                       *(v/255 for v in rgba), *uid)
    return data, (x, y, rgba, struct.pack('=2I', *uid))


def buffer(data):
    b = gen('Buffers')
    gl('BindBuffer', U, U)(0x8892, b)
    gl('BufferData', U, c.c_ssize_t, P, U)(0x8892, len(data), data, 0x88E4)
    size = I()
    gl('GetBufferParameteriv', U, U, P)(0x8892, 0x8764, c.byref(size))
    assert size.value == len(data)
    return b, size.value


def attr(i, count, stride, offset, divisor=0, integer=False):
    gl('EnableVertexAttribArray', U)(i)
    if integer:
        gl('VertexAttribIPointer', U, I, U, I, P)(i, count, 0x1405, stride, offset)
    else:
        gl('VertexAttribPointer', U, I, U, c.c_ubyte, I, P)(i, count, 0x1406, 0, stride, offset)
    gl('VertexAttribDivisor', U, U)(i, divisor)


def run(records, instanced, samples=3):
    n = len(records)
    vao = gen('VertexArrays')
    gl('BindVertexArray', U)(vao)
    payload = [r[0] for r in records]
    if instanced:
        buffers = [buffer(b''.join(VERTS))]
        attr(0, 2, 8, 0)
        buffers.append(buffer(b''.join(payload)))
        stride, base, divisor = 52, 0, 1
    else:
        buffers = [buffer(b''.join(v+r for r in payload for v in VERTS))]
        attr(0, 2, 60, 0)
        stride, base, divisor = 60, 8, 0
    for i, count, off in ((1,3,0),(2,3,12),(3,1,24),(4,4,28),(5,2,44)):
        attr(i, count, stride, base+off, divisor, i == 5)
    clear_f = gl('ClearBufferfv', U, I, P)
    clear_u = gl('ClearBufferuiv', U, I, P)
    draw = gl('DrawArrays', U, I, I)
    draw_i = gl('DrawArraysInstanced', U, I, I, I)
    finish = gl('Finish')
    zero, bg, far = (F*4)(0,0,0,0), (U*4)(*[0xffffffff]*4), (F*1)(1)
    def frame():
        clear_f(0x1800, 0, zero)
        clear_u(0x1800, 1, bg)
        clear_f(0x1801, 0, far)
        if instanced:
            draw_i(4, 0, 6, n)
        else:
            for i in range(n):
                draw(4, i*6, 6)
        finish()
    frame()
    times = []
    for _ in range(samples):
        start = time.perf_counter()
        frame()
        times.append(time.perf_counter()-start)
    images = []
    for attachment, fmt, typ, bpp in ((0,0x1908,0x1401,4),(1,0x8228,0x1405,8)):
        gl('ReadBuffer', U)(0x8CE0+attachment)
        data = c.create_string_buffer(W*H*bpp)
        gl('ReadPixels', I,I,I,I,U,U,P)(0,0,W,H,fmt,typ,data)
        images.append(data.raw)
    check()
    gl('DeleteVertexArrays', I, P)(1, c.byref(vao))
    for b, _ in buffers:
        gl('DeleteBuffers', I, P)(1, c.byref(b))
    return images, dict(draws=1 if instanced else n, buffer_bytes=sum(s for _,s in buffers),
                        seconds=times, fps=1/statistics.median(times))


def verify(images, expected):
    for x, y, rgba, uid in expected:
        p = y*W+x
        assert images[0][4*p:4*p+4] == rgba, (x,y,'color')
        assert images[1][8*p:8*p+8] == uid, (x,y,'id')
    assert images[1][:8] == b'\xff'*8, 'background ID'


def main():
    d, s, ctx = init()
    try:
        setup()
        get = gl('GetString', U, result=c.c_char_p)
        print(json.dumps(dict(renderer=get(0x1F01).decode(), vendor=get(0x1F00).decode(),
                              version=get(0x1F02).decode(), resolution=[W,H], vram_bytes=None)), flush=True)
        near, far = record(4, 0, -0.5), record(3, 0, 0.5)
        for records in ([far, near], [near, far]):
            for instanced in (False, True):
                verify(run(records, instanced, 1)[0], [near[1]])
        for n in (1000, 10000, 100000):
            records = [record(i) for i in range(n)]
            a, baseline = run(records, False)
            b, instanced = run(records, True)
            assert a == b, 'full framebuffer mismatch'
            verify(b, [r[1] for r in records])
            print(json.dumps(dict(instances=n, baseline=baseline, instanced=instanced,
                                  color_and_id_equal=True, oracle_centers=n, depth_overlap=True)), flush=True)
    finally:
        bind(E, 'eglMakeCurrent', U, P,P,P,P)(d,None,None,None)
        bind(E, 'eglDestroyContext', U, P,P)(d,ctx)
        bind(E, 'eglDestroySurface', U, P,P)(d,s)
        bind(E, 'eglTerminate', U, P)(d)


if __name__ == '__main__':
    main()
