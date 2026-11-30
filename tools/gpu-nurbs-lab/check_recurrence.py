"""Independent CPU float32 simulation; not a WGSL or GPU test."""
import numpy as np
from scipy.interpolate import BSpline

origin = np.array([1e8, -1e8, 2e8])
x = np.arange(8, dtype=np.float64)
pts = origin + np.stack([8*x, 20*np.sin(x), 4*np.cos(x)], axis=1)
w = np.array([1, .5, 2, 1.5, .75, 1, 1.25, 2])
w /= w.max()
k = np.array([0, 0, 0, 0, .25, .5, .5, .75, 1, 1, 1, 1])
hom = np.column_stack([(pts-origin)*w[:, None], w]).astype(np.float32)
k32 = k.astype(np.float32)
for count in (4096, 65536, 262144):
    t = np.arange(count, dtype=np.float32)/np.float32(count-1)
    t[:5] = [0, .25, .5, .75, 1]
    s = np.clip(np.searchsorted(k32, t, side="right")-1, 3, 7)
    d = hom[s[:, None]-3+np.arange(4)].copy()
    for r in range(1, 4):
        for j in range(3, r-1, -1):
            i = s-3+j
            den = k32[i+3-r+1]-k32[i]
            a = np.divide(t-k32[i], den, out=np.zeros_like(t), where=den>0)
            d[:, j] = (1-a[:, None])*d[:, j-1]+a[:, None]*d[:, j]
    approximate = (d[:, 3, :3]/d[:, 3, 3, None]).astype(np.float64)+origin
    reference = BSpline(k, np.column_stack([pts*w[:, None], w]), 3)(t.astype(np.float64))
    reference = reference[:, :3]/reference[:, 3, None]
    error = np.linalg.norm(approximate-reference, axis=1)
    print(f"{count}: max={error.max():.9g} mm rms={np.sqrt(np.mean(error*error)):.9g} mm")
    assert np.isfinite(error).all() and error.max() < .001
print("PASS: CPU float32 simulation vs SciPy f64 BSpline; not GPU validation")
