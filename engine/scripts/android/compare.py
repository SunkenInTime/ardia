import argparse
import json
import re
import statistics
import subprocess

RUNNERS = {"webview": "EngineComparison", "chromium": "ChromiumSmoke"}
METRICS = ("startupMs", "loadMs", "frameP95Ms", "frames", "browserPssKiB", "elapsedMs", "deviceChargeUah")


def rounds(count):
    for index in range(count):
        yield ("chromium", "webview") if index % 2 else ("webview", "chromium")


def parse(output, engine):
    rows = re.findall(r"ARDIA_MEASURE ([^\r\n]+)", output)
    if len(rows) != 1:
        raise ValueError(f"{engine} did not return exactly one measurement")
    values = dict(item.split("=", 1) for item in rows[0].split())
    if values.pop("package", "") != f"com.ardia.browser.{engine}.preview" or set(values) != set(METRICS):
        raise ValueError("Wrong engine or incomplete sample")
    sample = {}
    for key, value in values.items():
        if key == "deviceChargeUah" and value == "null":
            sample[key] = None
        else:
            sample[key] = int(value)
            if sample[key] <= 0:
                raise ValueError(f"Invalid {key}")
    if sample["elapsedMs"] < 10000:
        raise ValueError("Scroll did not finish")
    return sample


def measure(serial, engine):
    runner = f"com.ardia.browser.{engine}.preview.test/com.ardia.android.{RUNNERS[engine]}"
    command = ["adb", "-s", serial, "shell", "am", "instrument", "-w", "-e", "measure", "true", runner]
    output = subprocess.check_output(command, timeout=100, text=True)
    return parse(output, engine)


def main():
    args = argparse.ArgumentParser()
    args.add_argument("serial")
    serial = args.parse_args().serial
    for engine in RUNNERS:
        measure(serial, engine)
    samples = {engine: [] for engine in RUNNERS}
    for index, pair in enumerate(rounds(8)):
        for engine in pair:
            sample = measure(serial, engine)
            samples[engine].append(sample)
            print(json.dumps(dict(pair=index, engine=engine, **sample)), flush=True)
    for metric in METRICS:
        values = {engine: [s[metric] for s in series] for engine, series in samples.items()}
        if metric == "deviceChargeUah":
            continue
        result = {}
        for engine, series in values.items():
            median = statistics.median(series)
            result[engine] = {"median": median, "mad": statistics.median(abs(x - median) for x in series)}
        print(json.dumps({"metric": metric, **result}))


if __name__ == "__main__":
    main()
