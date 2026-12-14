#!/usr/bin/env python3
"""Synthetic phrases with known audio boundaries for measuring commitment delay."""
import argparse
import array
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import wave


def synthesize(root, index, language, text):
    path = root / f'phrase-{index}.wav'
    subprocess.run(['espeak-ng', '-v', 'en-us' if language == 'en' else 'de', '-s', '150',
                    '-w', str(path), text], check=True)
    with wave.open(str(path)) as stream:
        if stream.getnchannels() != 1 or stream.getsampwidth() != 2:
            raise RuntimeError('Unexpected synthesizer output format')
        rate = stream.getframerate()
        pcm = array.array('h', stream.readframes(stream.getnframes()))
    if sys.byteorder != 'little':
        pcm.byteswap()
    step = rate / 16000
    return [round(pcm[min(int(i * step), len(pcm) - 1)] * (1 - (i * step) % 1)
                  + pcm[min(int(i * step) + 1, len(pcm) - 1)] * ((i * step) % 1))
            for i in range(int(len(pcm) / step))]


def main():
    p = argparse.ArgumentParser()
    p.add_argument('output', type=Path)
    p.add_argument('base_config', type=Path)
    a = p.parse_args()
    a.output.mkdir(parents=True, exist_ok=True)
    english = [
        'We are testing a local speech recognition system.',
        'Please keep every word in the final sentence.',
        'The microphone stays active while the computer works.',
        'Now the recording is finished and the text is complete.',
    ]
    german = [
        'Wir testen heute eine lokale Anwendung zur Spracherkennung.',
        'Bitte behalte jedes Wort im letzten Satz.',
        'Das Mikrofon bleibt aktiv während der Computer arbeitet.',
        'Jetzt ist die Aufnahme beendet und der Text ist vollständig.',
    ]
    inputs = [
        ('en-timed', 'en', [('en', text) for text in english]),
        ('de-timed', 'de', [('de', text) for text in german]),
        ('mixed-timed', 'auto', list(zip(['en', 'de', 'en', 'de'],
                                        [english[0], german[1], english[2], german[3]]))),
    ]
    manifest = []
    for name, language, phrases in inputs:
        samples = [0] * 4800
        boundaries = []
        for index, (lang, text) in enumerate(phrases):
            pcm = synthesize(a.output, f'{name}-{index}', lang, text)
            # Strip only literal zero-padding, leaving the actual synthesizer envelope intact.
            while pcm and pcm[-1] == 0:
                pcm.pop()
            boundaries.append(dict(text=text, language=lang, start=len(samples) / 16000,
                                   end=(len(samples) + len(pcm)) / 16000))
            samples.extend(pcm)
            samples.extend([0] * 4000)  # 250 ms; below Voicer's default pause threshold.
        samples.extend([0] * 800)
        path = a.output / f'{name}.wav'
        data = array.array('h', samples)
        if sys.byteorder != 'little':
            data.byteswap()
        with wave.open(str(path), 'wb') as stream:
            stream.setparams((1, 2, 16000, 0, 'NONE', 'not compressed'))
            stream.writeframes(data.tobytes())
        manifest.append(dict(id=name, language=language, wav=path.name, seconds=len(samples) / 16000,
                             reference=' '.join(text for _, text in phrases), phrases=boundaries,
                             sha256=hashlib.sha256(path.read_bytes()).hexdigest(), synthetic=True))
    (a.output / 'manifest.json').write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + '\n')
    config = json.loads(a.base_config.read_text())
    config['corpus'] = str(a.output.resolve())
    (a.output / 'config.json').write_text(json.dumps(config, indent=2) + '\n')
    print('\n'.join(f"{c['id']}: {c['seconds']:.2f}s" for c in manifest))


if __name__ == '__main__':
    main()
