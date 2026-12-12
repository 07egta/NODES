"""Opt-in GL compute-to-instanced-draw fixture; not the desktop renderer."""
# SPDX-License-Identifier: MIT OR Apache-2.0
import argparse
import ctypes as c
import json
import math
import statistics
import struct
import time

U, I, F, P = c.c_uint, c.c_int, c.c_float, c.c_void_p
b = None


def gl(*args, **kwargs):
    return b.gl(*args, **kwargs)
ARRAY, SSBO = 0x8892, 0x90D2
STRIDE, MAX_COUNT, BUDGET = 52, 100_000, 32 * 1024 * 1024
SHADER = '''#version 430 core
layout(local_size_x=64) in;
layout(std430,binding=0) readonly buffer Input { uint src[]; };
layout(std430,binding=1) writeonly buffer Output { uint dst[]; };
uniform uint count;
uniform uint axis;
void main() {
    uint i=gl_GlobalInvocationID.x;
    if(i>=count) return;
    uint base=13u*i;
    for(uint j=0u;j<13u;++j)
        dst[base+j]=src[base+j] ^ (j==axis ? 0x80000000u : 0u);
}
'''


class Revision:
    """Exact byte identity, fixed capacity and monotone caller revisions."""
    def __init__(self, size, stride):
        if not 0 < stride <= size <= BUDGET or size % stride:
            raise ValueError('capacity')
        self.size, self.stride = size, stride
        self.number, self.data = -1, None

    def plan(self, revision, data):
        if type(revision) is not int or revision < 0 or revision < self.number:
            raise ValueError('stale revision')
        if type(data) is not bytes or len(data) != self.size:
            raise ValueError('payload size or type')
        if data == self.data:
            return 0, 0
        if revision == self.number:
            raise ValueError('different data at same revision')
        if self.data is None:
            return 0, self.size
        step = self.stride
        first, last = 0, self.size
        while data[first:first+step] == self.data[first:first+step]:
            first += step
        while data[last-step:last] == self.data[last-step:last]:
            last -= step
        return first, last

    def commit(self, revision, data):
        self.number, self.data = revision, data


def allocation_bytes(n, resident):
    if type(n) is not int or not 0 < n <= MAX_COUNT:
        raise ValueError('instance count')
    size = 48 + STRIDE*n*(3 if resident else 5)
    if size > BUDGET:
        raise ValueError('buffer budget')
    return size


def expect_error(fn):
    try:
        fn()
    except ValueError:
        return
    raise AssertionError('invalid operation accepted')


def self_test():
    r = Revision(16, 4)
    data = bytes(16)
    assert r.plan(0, data) == (0, 16)
    r.commit(0, data)
    assert r.plan(0, data) == (0, 0)
    changed = data[:5] + b'\x01' + data[6:]
    assert r.plan(1, changed) == (4, 8)
    assert r.plan(1, data) == (0, 0)
    expect_error(lambda: r.plan(0, changed))
    expect_error(lambda: r.plan(-1, data))
    expect_error(lambda: r.plan(1, b''))
    assert r.number == 0 and r.data == data
    r.commit(2, changed)
    expect_error(lambda: r.plan(1, changed))
    assert r.plan(3, bytes([1])*16) == (0, 16)
    packed = struct.pack("=13I", *range(13))
    expected = list(range(13)); expected[2] ^= 0x80000000; expected[5] ^= 0x80000000
    assert cpu_reference(packed) == struct.pack("=13I", *expected)
    assert cpu_reference(cpu_reference(packed)) == packed
    expect_error(lambda: cpu_reference(b"bad"))
    assert allocation_bytes(100_000, True) == 15_600_048
    assert allocation_bytes(100_000, False) == 26_000_048
    for n in (0, -1, 100_001, 1.0):
        expect_error(lambda: allocation_bytes(n, True))


def allocate(size):
    handle = b.gen('Buffers')
    gl('BindBuffer', U, U)(ARRAY, handle)
    gl('BufferData', U, c.c_ssize_t, P, U)(ARRAY, size, None, 0x88E8)
    actual = I()
    gl('GetBufferParameteriv', U, U, P)(ARRAY, 0x8764, c.byref(actual))
    assert actual.value == size
    b.check()
    return handle


def upload(handle, start, data):
    gl('BindBuffer', U, U)(ARRAY, handle)
    gl('BufferSubData', U, c.c_ssize_t, c.c_ssize_t, P)(ARRAY, start, len(data), data)
    b.check()


class Context:
    """One thread/current GL context. Destruction invalidates all leases."""
    def __enter__(self):
        if hasattr(self, "live"):
            raise ValueError("context is single-use")
        self.d, self.surface, self.ctx = b.init()
        self.live = True
        try:
            major, minor = I(), I()
            gl('GetIntegerv', U, P)(0x821B, c.byref(major))
            gl('GetIntegerv', U, P)(0x821C, c.byref(minor))
            if (major.value, minor.value) < (4, 3):
                raise RuntimeError('GL 4.3 compute required; use CPU fallback')
            b.setup()
            program = I()
            gl('GetIntegerv', U, P)(0x8B8D, c.byref(program))
            self.render = program.value
            shader = b.shader(0x91B9, SHADER)
            self.compute = gl('CreateProgram', result=U)()
            gl('AttachShader', U, U)(self.compute, shader)
            gl('LinkProgram', U)(self.compute)
            linked = I()
            gl('GetProgramiv', U, U, P)(self.compute, 0x8B82, c.byref(linked))
            assert linked.value, 'compute link failed'
            gl('DeleteShader', U)(shader)
            loc = gl('GetUniformLocation', U, c.c_char_p, result=I)
            self.count = loc(self.compute, b'count')
            self.axis = loc(self.compute, b'axis')
            assert min(self.count, self.axis) >= 0
            b.check()
            return self
        except BaseException:
            self.__exit__(None, None, None)
            raise

    def __exit__(self, *_):
        self.live = False
        b.bind(b.E, 'eglMakeCurrent', U, P,P,P,P)(self.d,None,None,None)
        b.bind(b.E, 'eglDestroyContext', U, P,P)(self.d,self.ctx)
        b.bind(b.E, 'eglDestroySurface', U, P,P)(self.d,self.surface)
        b.bind(b.E, 'eglTerminate', U, P)(self.d)


class Batch:
    """Synchronous preview-only resident buffers; never export CAD geometry."""
    def __init__(self, context, n, resident):
        self.context, self.n, self.resident = context, n, resident
        self.size = STRIDE*n
        self.logical_bytes = allocation_bytes(n, resident)
        self.closed = False
        self.ensure_live()
        self.vertices = Revision(48, 8)
        self.instances = Revision(self.size, STRIDE)
        self.mesh = allocate(48)
        self.source, self.mid, self.out = (allocate(self.size) for _ in range(3))
        self.buffers = [self.mesh, self.source, self.mid, self.out]
        if resident:
            self.second, self.draw = self.mid, self.out
        else:
            self.second, self.draw = allocate(self.size), allocate(self.size)
            self.buffers.extend([self.second, self.draw])
        self.vao = b.gen('VertexArrays')
        gl('BindVertexArray', U)(self.vao)
        gl('BindBuffer', U, U)(ARRAY, self.mesh)
        b.attr(0, 2, 8, 0)
        gl('BindBuffer', U, U)(ARRAY, self.draw)
        for i, count, offset in ((1,3,0),(2,3,12),(3,1,24),(4,4,28),(5,2,44)):
            b.attr(i, count, STRIDE, offset, 1, i == 5)
        b.check()

    def ensure_live(self):
        if self.closed or not self.context.live:
            raise ValueError('retired buffer lease')
        current = b.bind(b.E, 'eglGetCurrentContext', P)()
        if current != self.context.ctx:
            raise ValueError('wrong GL context')

    def update(self, geometry_revision, mesh, instance_revision, data):
        self.ensure_live()
        # Validate both revisions before any write; a partial GL failure retires the batch.
        plans = [(self.vertices, self.mesh, geometry_revision, mesh),
                 (self.instances, self.source, instance_revision, data)]
        ranges = [state.plan(rev, payload) for state, _, rev, payload in plans]
        try:
            for (_, handle, _, payload), (lo, hi) in zip(plans, ranges):
                if hi > lo:
                    upload(handle, lo, payload[lo:hi])
            for state, _, rev, payload in plans:
                state.commit(rev, payload)
        except BaseException:
            self.close()
            raise
        return sum(hi-lo for lo, hi in ranges)

    def stage(self, source, output, axis):
        ctx = self.context
        gl('UseProgram', U)(ctx.compute)
        gl('Uniform1ui', I, U)(ctx.count, self.n)
        gl('Uniform1ui', I, U)(ctx.axis, axis)
        gl('BindBufferBase', U, U, U)(SSBO, 0, source)
        gl('BindBufferBase', U, U, U)(SSBO, 1, output)
        gl('DispatchCompute', U,U,U)((self.n+63)//64,1,1)
        # Storage -> storage, vertex fetch or host buffer read (depending on consumer).
        gl('MemoryBarrier', U)(0x2000 | 0x0001 | 0x0200)

    def bridge(self, source, destination):
        gl('BindBuffer', U, U)(ARRAY, source)
        data = c.create_string_buffer(self.size)
        gl('GetBufferSubData', U, c.c_ssize_t, c.c_ssize_t, P)(ARRAY,0,self.size,data)
        gl('BindBuffer', U, U)(ARRAY,destination)
        gl('BufferSubData', U, c.c_ssize_t, c.c_ssize_t, P)(ARRAY,0,self.size,data)

    def frame(self):
        self.ensure_live()
        if self.vertices.data is None or self.instances.data is None:
            raise ValueError('uninitialized revision')
        try:
            self.stage(self.source, self.mid, 2)
            if not self.resident:
                self.bridge(self.mid, self.second)
            self.stage(self.second, self.out, 5)
            if not self.resident:
                self.bridge(self.out, self.draw)
            gl('UseProgram', U)(self.context.render)
            gl('BindVertexArray', U)(self.vao)
            gl('ClearBufferfv', U,I,P)(0x1800,0,(F*4)(0,0,0,0))
            gl('ClearBufferuiv', U,I,P)(0x1800,1,(U*4)(*[0xffffffff]*4))
            gl('ClearBufferfv', U,I,P)(0x1801,0,(F*1)(1))
            gl('DrawArraysInstanced', U,I,I,I)(4,0,6,self.n)
            gl('Finish')()  # all uses finish before update or retirement
            b.check()
        except BaseException:
            self.close()
            raise

    def close(self):
        if not self.closed and self.context.live:
            self.ensure_live()
            gl('Finish')()
            gl('DeleteVertexArrays', I,P)(1,c.byref(self.vao))
            for handle in self.buffers:
                gl('DeleteBuffers', I,P)(1,c.byref(handle))
        self.closed = True


def read_frame():
    images = []
    for attachment, fmt, typ, bpp in ((0,0x1908,0x1401,4),(1,0x8228,0x1405,8)):
        gl('ReadBuffer', U)(0x8CE0+attachment)
        data = c.create_string_buffer(b.W*b.H*bpp)
        gl('ReadPixels', I,I,I,I,U,U,P)(0,0,b.W,b.H,fmt,typ,data)
        images.append(data.raw)
    b.check()
    return images


def fixture(n):
    records = [b.record(i) for i in range(n)]
    data = b''.join(row[0] for row in records)
    expected = [(b.W-1-x,b.H-1-y,color,uid) for _, (x,y,color,uid) in records]
    return b''.join(b.VERTS), data, expected


def cpu_reference(data):
    # Independent bit-preserving preview transform, usable without an adapter.
    if not isinstance(data, bytes) or not 0 < len(data) <= STRIDE*MAX_COUNT or len(data)%STRIDE:
        raise ValueError("invalid instance payload")
    result = bytearray(data)
    for offset in range(0, len(result), STRIDE):
        for word in (2,5):
            at = offset+4*word
            value, = struct.unpack_from("=I", result, at)
            struct.pack_into("=I", result, at, value ^ 0x80000000)
    return bytes(result)


def verify_output(batch, data):
    gl("BindBuffer", U, U)(ARRAY, batch.out)
    readback = c.create_string_buffer(batch.size)
    gl("GetBufferSubData", U, c.c_ssize_t, c.c_ssize_t, P)(ARRAY,0,batch.size,readback)
    b.check()
    assert readback.raw == cpu_reference(data), "GPU packed output differs from CPU reference"


def stats(times):
    return dict(p50_ms=statistics.median(times)*1000,
                p95_ms=sorted(times)[math.ceil(.95*len(times))-1]*1000,
                synchronized_fps=1/statistics.median(times), seconds=times)


def measure(ctx, n, samples):
    mesh, data, expected = fixture(n)
    baseline, resident = Batch(ctx,n,False), Batch(ctx,n,True)
    try:
        for batch in (baseline,resident):
            assert batch.update(0,mesh,0,data) == 48+len(data)
            assert batch.update(0,mesh,0,data) == 0
            batch.frame()
        times = [[],[]]
        for i in range(samples):
            for mode in (0,1) if i%2 == 0 else (1,0):
                start = time.perf_counter()
                (baseline,resident)[mode].frame()
                times[mode].append(time.perf_counter()-start)
        baseline.frame(); a = read_frame()
        resident.frame(); z = read_frame()
        assert a == z, 'full framebuffer mismatch'
        b.verify(z, expected)
        verify_output(resident, data)
        # Instance color update (same 64-bit ID). Geometry change independently.
        edited = bytearray(data)
        struct.pack_into('=f', edited, 28, 1.0)
        edited = bytes(edited)
        bigger = b''.join(struct.pack('=2f', *(v*1.4 for v in struct.unpack('=2f', p))) for p in b.VERTS)
        for batch in (baseline,resident):
            expect_error(lambda: batch.update(0,mesh,0,edited))
            assert batch.update(0,mesh,1,edited) == STRIDE
            expect_error(lambda: batch.update(1,bigger,0,data))
            assert batch.update(1,bigger,1,edited) == 48
            assert batch.update(2,bigger,2,edited) == 0
            expect_error(lambda: batch.update(1,bigger,2,edited))
        baseline.frame(); a2 = read_frame()
        resident.frame(); z2 = read_frame()
        assert a2 == z2 and z2 != z
        verify_output(resident, edited)
        x,y,_,uid = expected[0]
        b.verify(z2, [(x,y,b'\xff\x00\x00\xff',uid)])
        return dict(instances=n, samples=samples, draws_per_frame=1, compute_dispatches=2,
                    initial_upload_bytes=48+len(data), unchanged_upload_bytes=0,
                    one_instance_edit_bytes=STRIDE, mesh_edit_bytes=48,
                    verification_image_readback_bytes=b.W*b.H*12,
                    verification_buffer_readback_bytes=len(data),
                    baseline=dict(**stats(times[0]), bridge_bytes_per_frame=4*len(data),
                                  buffer_payload_bytes=baseline.logical_bytes),
                    resident=dict(**stats(times[1]), bridge_bytes_per_frame=0,
                                  buffer_payload_bytes=resident.logical_bytes),
                    actual_vram_bytes=None, all_centers_verified=n, revision_parity=True)
    finally:
        baseline.close(); resident.close()


def recovery_test():
    mesh, data, expected = fixture(65)  # partial compute workgroup
    with Context() as ctx:
        old = Batch(ctx,65,True)
        old.update(4,mesh,7,data)
        old.frame(); before = read_frame()
        b.verify(before, expected)
    # Real context destruction, not a simulated hardware reset; CPU data survives.
    expect_error(old.frame)
    expect_error(ctx.__enter__)
    with Context() as ctx:
        expect_error(old.frame)
        new = Batch(ctx,65,True)
        try:
            expect_error(new.frame)
            assert new.update(4,mesh,7,data) == 48+len(data)
            new.frame()
            assert read_frame() == before
        finally:
            new.close()
        expect_error(new.frame)
    old.close()


def main():
    global b
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--self-test', action='store_true')
    parser.add_argument('--samples', type=int, default=20)
    parser.add_argument('--counts', type=int, nargs='+', default=[1000,10000,100000])
    args = parser.parse_args()
    self_test()
    if args.self_test:
        print('revision and budget tests passed')
        return
    if not 1 <= args.samples <= 100:
        parser.error('samples must be 1..100')
    for n in args.counts:
        allocation_bytes(n, False)
    import benchmark as b
    recovery_test()
    with Context() as ctx:
        get = gl('GetString', U, result=c.c_char_p)
        print(json.dumps(dict(renderer=get(0x1F01).decode(), vendor=get(0x1F00).decode(),
                              version=get(0x1F02).decode(), resolution=[b.W,b.H],
                              context_recreation=True, hardware_loss_tested=False)), flush=True)
        for n in args.counts:
            print(json.dumps(measure(ctx,n,args.samples)), flush=True)


if __name__ == '__main__':
    main()
