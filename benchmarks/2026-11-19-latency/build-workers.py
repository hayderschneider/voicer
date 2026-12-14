#!/usr/bin/env python3
"""Link benchmark workers against existing static builds; write exact run commands."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess


def link(source, includes, libraries, system, output):
    command = ['g++', '-O3', '-std=c++17', str(source)]
    command += [f'-I{p}' for p in includes]
    command += ['-Wl,--start-group', *map(str, libraries), '-Wl,--end-group']
    command += [f'-l{lib}' for lib in system]
    command += ['-o', str(output)]
    subprocess.run(command, check=True)


def archive(build, name):
    paths = sorted(build.rglob(f'lib{name}.a'))
    if not paths:
        raise FileNotFoundError(f'lib{name}.a under {build}')
    return paths[0]


def main():
    p = argparse.ArgumentParser()
    p.add_argument('--current', type=Path, required=True, help='Existing whisper install prefix')
    p.add_argument('--reference', type=Path, help='Optional exact native build from the earlier benchmark')
    p.add_argument('--whisper-source', type=Path, required=True)
    p.add_argument('--whisper-build', type=Path, required=True)
    p.add_argument('--transcribe-source', type=Path, required=True)
    p.add_argument('--transcribe-build', type=Path, required=True)
    p.add_argument('--installed-models', type=Path, required=True)
    p.add_argument('--models', type=Path, required=True)
    p.add_argument('--corpus', type=Path, required=True)
    p.add_argument('--output', type=Path, required=True)
    a = p.parse_args()
    for key, value in vars(a).items():
        if isinstance(value, Path):
            setattr(a, key, value.resolve())
    a.output.mkdir(parents=True, exist_ok=True)
    here = Path(__file__).resolve().parent
    libnames = ['whisper', 'ggml', 'ggml-cpu', 'ggml-vulkan', 'ggml-base']
    current = [a.current / 'lib64' / f'lib{n}.a' for n in libnames]
    newer = [archive(a.whisper_build, n) for n in libnames]
    parakeet = [archive(a.transcribe_build, n) for n in ['transcribe', *libnames[1:]]]
    system = ['vulkan', 'gomp', 'dl', 'pthread', 'm']
    link(here / 'whisper-worker.cpp', [a.current / 'include'], current, system, a.output / 'whisper-current')
    link(here / 'whisper-worker.cpp', [a.whisper_source / 'include', a.whisper_source / 'ggml/include'], newer, system, a.output / 'whisper-new')
    link(here / 'parakeet-worker.cpp', [a.transcribe_source / 'include'], parakeet, system, a.output / 'parakeet')
    warm = str(a.corpus / 'en-dictation.wav')
    vad = str(a.installed_models / 'ggml-silero-v5.1.2.bin')
    baseline = str(a.installed_models / 'ggml-large-v3-turbo-q5_0.bin')
    model = str(a.models / 'parakeet-tdt-0.6b-v3-Q8_0.gguf')
    engines = {
        'whisper-current-q5': [str(a.output / 'whisper-current'), baseline, vad, warm],
        'whisper-new-q5': [str(a.output / 'whisper-new'), baseline, vad, warm],
        'whisper-current-q8': [str(a.output / 'whisper-current'), str(a.models / 'ggml-large-v3-turbo-q8_0.bin'), vad, warm],
        'whisper-current-f16': [str(a.output / 'whisper-current'), str(a.models / 'ggml-large-v3-turbo.bin'), vad, warm],
        'whisper-current-small': [str(a.output / 'whisper-current'), str(a.models / 'ggml-small.bin'), vad, warm],
        'parakeet-vulkan-q8': [str(a.output / 'parakeet'), model, 'vulkan', warm],
        'parakeet-cpu-q8': [str(a.output / 'parakeet'), model, 'cpu', warm],
    }
    reference = []
    if a.reference:
        reference = [a.reference / 'lib64' / f'lib{n}.a' for n in libnames]
        link(here / 'whisper-worker.cpp', [a.reference / 'include'], reference, system, a.output / 'whisper-reference')
        engines['whisper-reference-q5'] = [str(a.output / 'whisper-reference'), baseline, vad, warm]
    metadata = dict(corpus=str(a.corpus), engines=engines, threads=8,
                    omp_wait_policy='PASSIVE', whisper_fixed_language=True,
                    parakeet_language='automatic', flash_attention=True,
                    whisper_vad=True, parakeet_vad=False,
                    stage_timing_basis={'whisper': 'encode_ms per encoder pass, decode_ms per decoder invocation; NOT stage totals',
                                        'parakeet': 'per recognition call totals'},
                    note='Native recognition only; corpus is synthetic. Warmups excluded. No application integration.')
    metadata['source_commits'] = {}
    for name, source in [('transcribe', a.transcribe_source), ('whisper_new', a.whisper_source)]:
        metadata['source_commits'][name] = subprocess.check_output(['git', '-C', str(source), 'rev-parse', 'HEAD'], text=True).strip()
    metadata['library_sha256'] = {}
    for path in current + newer + parakeet + reference:
        with path.open('rb') as stream:
            metadata['library_sha256'][str(path)] = hashlib.file_digest(stream, 'sha256').hexdigest()
    metadata['binary_sha256'] = {}
    for name in ['whisper-current', 'whisper-new', 'parakeet'] + (['whisper-reference'] if a.reference else []):
        with (a.output / name).open('rb') as stream:
            metadata['binary_sha256'][name] = hashlib.file_digest(stream, 'sha256').hexdigest()
    metadata['downloads'] = json.loads((a.models / 'downloads.json').read_text())
    for label, path in [('kernel', Path('/proc/sys/kernel/osrelease')),
                        ('platform_profile', Path('/sys/firmware/acpi/platform_profile')),
                        ('cpu_governor', Path('/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor'))]:
        metadata[label] = path.read_text().strip() if path.exists() else None
    metadata['cpu'] = next(line.split(':', 1)[1].strip() for line in Path('/proc/cpuinfo').read_text().splitlines() if line.startswith('model name'))
    (a.output / 'config.json').write_text(json.dumps(metadata, indent=2) + '\n')


if __name__ == '__main__':
    main()
