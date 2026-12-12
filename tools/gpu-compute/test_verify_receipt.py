"""Synthetic schema/acceptance regressions; no GPU or Rust execution."""

import csv
import io
import unittest

from verify_receipt import BUDGET, COUNTS, HEADER, MAX_FILE, validate

SHA = "a" * 40


def synthetic(mode):
    rows = []
    gpu = mode != "cpu"
    for count in COUNTS:
        for pair in range(6):
            row = dict.fromkeys(HEADER, "")
            row.update(mode="--" + mode, preset="fixed test preset", count=str(count),
                       phase="cold" if pair == 0 else "warm", pair=str(pair),
                       cpu_only_wall_ns="100", cpu_reference_ns="20",
                       independent_max_abs_error="0", budget_bytes=str(BUDGET),
                       logical_buffer_bytes=str(64 * count + 64 if gpu else 0),
                       init_status="hardware_class_adapter" if gpu else "cpu_requested",
                       actual_backend="GpuVerified" if gpu else "Cpu",
                       auto_route="GpuMeasured" if gpu else "CpuForced")
            if gpu:
                row.update(adapter="Synthetic, not hardware", device_type="IntegratedGpu",
                           backend={"dx12": "Dx12", "vulkan": "Vulkan"}[mode],
                           driver="driver", driver_info="test", vendor_id="32902", device_id="1",
                           gpu_dispatch_readback_ns="40", validation_ns="10",
                           gpu_attempt_end_to_end_ns="80",
                           successful_upload_payload_bytes=str(32 * count + 64),
                           successful_download_payload_bytes=str(16 * count))
                if pair == 0:
                    row.update(init_ns="1000", cold_init_plus_attempt_ns="1080")
            rows.append(row)
    return rows


def encode(rows):
    output = io.StringIO(newline="")
    writer = csv.DictWriter(output, fieldnames=HEADER)
    writer.writeheader()
    writer.writerows(rows)
    return output.getvalue().encode("utf-8")


class ReceiptTest(unittest.TestCase):
    def audit(self, rows, mode="dx12", **kwargs):
        options = dict(expect=mode, source_sha=SHA, build="release", exit_code=0)
        options.update(kwargs)
        return validate(encode(rows), **options)

    def test_cpu_and_gpu_receipt_are_distinct(self):
        for mode in ("cpu", "dx12", "vulkan"):
            with self.subTest(mode=mode):
                summary = self.audit(synthetic(mode), mode)
                self.assertEqual(len(summary["groups"]), 6)
                self.assertFalse(summary["physical_hardware_attested"])
                self.assertIsNone(summary["physical_vram_bytes"])
                last = summary["groups"][-1]
                self.assertEqual(last["logical_buffer_bytes"], 0 if mode == "cpu" else 4194368)
                self.assertEqual(last["warm_cpu_over_gpu_ratio"], None if mode == "cpu" else 1.25)

    def test_nonzero_exit_incomplete_duplicate_and_order(self):
        rows = synthetic("dx12")
        for altered in (rows[:-1], rows + rows[:1], rows[:1] + rows[:1] + rows[2:],
                        rows[1:2] + rows[:1] + rows[2:]):
            with self.assertRaises(ValueError):
                self.audit(altered)
        with self.assertRaises(ValueError):
            self.audit(rows, exit_code=1)
        with self.assertRaises(ValueError):
            self.audit(rows, source_sha="abc")

    def test_wrong_backend_adapter_identity_and_fallback(self):
        for field, bad in (("backend", "Vulkan"), ("adapter", "different"),
                           ("driver", "different"), ("actual_backend", "CpuFallback(Timeout)"),
                           ("init_status", "init_failed:Unavailable"),
                           ("device_type", "Cpu"), ("mode", "--cpu"), ("preset", "different")):
            rows = synthetic("dx12")
            rows[-1][field] = bad
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.audit(rows)
        rows = synthetic("dx12")
        for row in rows:
            row["device_type"] = "Cpu"
        with self.assertRaises(ValueError):
            self.audit(rows)

    def test_invalid_measurement_and_budget(self):
        for field, bad in (("cpu_only_wall_ns", "-1"), ("cpu_reference_ns", "81"),
                           ("gpu_attempt_end_to_end_ns", "69"), ("validation_ns", ""),
                           ("init_ns", "1"), ("successful_upload_payload_bytes", "1"),
                           ("successful_download_payload_bytes", "0"),
                           ("logical_buffer_bytes", str(BUDGET + 1)),
                           ("budget_bytes", "1"), ("independent_max_abs_error", "nan"),
                           ("independent_max_abs_error", "inf"),
                           ("independent_max_abs_error", "0.008"), ("auto_route", "CpuForced")):
            rows = synthetic("dx12")
            rows[-1][field] = bad
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.audit(rows)
        rows = synthetic("dx12")
        rows[0]["cold_init_plus_attempt_ns"] = "1079"
        with self.assertRaises(ValueError):
            self.audit(rows)

    def test_cpu_cannot_claim_gpu_and_route_threshold(self):
        rows = synthetic("cpu")
        rows[-1]["gpu_attempt_end_to_end_ns"] = "0"
        with self.assertRaises(ValueError):
            self.audit(rows, "cpu")
        rows = synthetic("dx12")
        for row in rows:
            row["gpu_attempt_end_to_end_ns"] = "81"
            row["auto_route"] = "CpuNotFaster"
            if row["pair"] == "0":
                row["cold_init_plus_attempt_ns"] = "1081"
        self.assertEqual(self.audit(rows)["groups"][0]["auto_route"], "CpuNotFaster")
        for row in rows:
            row["cpu_only_wall_ns"] = "0"
            row["auto_route"] = "CpuUnmeasured"
        self.assertEqual(self.audit(rows)["groups"][0]["auto_route"], "CpuUnmeasured")

    def test_bounded_input_and_schema(self):
        options = dict(expect="cpu", source_sha=SHA, build="debug", exit_code=0)
        for invalid in (b"", b"x" * (MAX_FILE + 1), b"x,y\n1,2\n",
                        encode(synthetic("cpu")).replace(b"fixed test preset", b"bad\0preset")):
            with self.subTest(length=len(invalid)), self.assertRaises(ValueError):
                validate(invalid, **options)
        summary = validate(b"\xef\xbb\xbf" + encode(synthetic("cpu")), **options)
        self.assertEqual(summary["classification"], "cpu_only")


if __name__ == "__main__":
    unittest.main()
