#!/usr/bin/env python3
"""Generate a deterministic, synthetic EN/DE benchmark corpus. No user recordings."""
import array
import hashlib
import json
import math
from pathlib import Path
import random
import subprocess
import sys
import wave

root = Path(sys.argv[1])
root.mkdir(parents=True, exist_ok=True)
cases = [
    ('en-command', 'en', 'Go to voicer.'),
    ('de-command', 'de', 'Nächster Arbeitsbereich.'),
    ('en-dictation', 'en', 'Please review the changes in the repository. Then run the tests and write a short summary for the next team meeting.'),
    ('de-dictation', 'de', 'Bitte prüfe die Änderungen im Repository und schreibe eine kurze Zusammenfassung für das nächste Meeting. Danach möchte ich wieder auf Englisch diktieren.'),
    ('en-long', 'en', 'We are testing the performance of a local transcription application. The goal is to process the same recording more quickly without losing words or changing their meaning. First, measure the time spent encoding the audio. Next, measure the time spent decoding the text. Compare several settings using the same computer and the same model. Include short commands, longer paragraphs, and recordings with background noise. Do not change the silence timeout during this experiment. The final sentence is important: please keep the entire recording, including these last words.'),
    ('de-long', 'de', 'Wir testen heute die Geschwindigkeit einer lokalen Anwendung zur Spracherkennung. Die Aufnahme soll schneller verarbeitet werden, ohne dass Wörter verloren gehen oder ihre Bedeutung verändert wird. Zuerst messen wir die Verarbeitung des Audios und danach die Erzeugung des Textes. Alle Einstellungen werden auf demselben Computer mit demselben Modell verglichen. Kurze Befehle und längere Absätze gehören ebenfalls zum Versuch. Auch Hintergrundgeräusche sollen berücksichtigt werden. Die Wartezeit nach dem Sprechen bleibt während dieses Tests unverändert. Der letzte Satz ist besonders wichtig: Bitte behalte die vollständige Aufnahme einschließlich dieser letzten Wörter.'),
]
manifest = []
for name, language, text in cases:
    raw = root / f'{name}-raw.wav'
    subprocess.run(['espeak-ng', '-v', 'en-us' if language == 'en' else 'de', '-s', '150', '-w', str(raw), text], check=True)
    with wave.open(str(raw)) as stream:
        assert stream.getsampwidth() == 2 and stream.getnchannels() == 1
        rate = stream.getframerate()
        samples = array.array('h', stream.readframes(stream.getnframes()))
        if sys.byteorder != 'little': samples.byteswap()
    step = rate / 16000
    pcm = [samples[min(int(i * step), len(samples) - 1)] * (1 - (i * step) % 1)
           + samples[min(int(i * step) + 1, len(samples) - 1)] * ((i * step) % 1)
           for i in range(int(len(samples) / step))]
    pcm = [0.0] * 4800 + pcm + [0.0] * 4800
    for noisy in ([False, True] if name.endswith('dictation') else [False]):
        case = name.replace('dictation', 'noisy') if noisy else name
        data = pcm
        if noisy:
            rng = random.Random(42 if language == 'en' else 43)
            rms = math.sqrt(sum(x*x for x in pcm) / len(pcm))
            noise = rms / (10 ** (3 / 20))  # 3 dB relative to whole-clip RMS, including pauses
            data = [0.6 * (x + rng.gauss(0, noise)) for x in pcm]
        encoded = array.array('h', [max(-32768, min(32767, round(x))) for x in data])
        if sys.byteorder != 'little': encoded.byteswap()
        path = root / f'{case}.wav'
        with wave.open(str(path), 'wb') as stream:
            stream.setparams((1, 2, 16000, 0, 'NONE', 'not compressed'))
            stream.writeframes(encoded.tobytes())
        manifest.append(dict(id=case, language=language, reference=text, wav=path.name,
                             seconds=len(data)/16000, sha256=hashlib.sha256(path.read_bytes()).hexdigest(),
                             synthetic=True, noise_snr_db=3 if noisy else None))
    raw.unlink()
(root / 'manifest.json').write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + '\n')
(root / 'manifest.tsv').write_text(''.join(f"{c['id']}\t{c['language']}\t{root / c['wav']}\n" for c in manifest))
print('\n'.join(f"{c['id']}: {c['seconds']:.1f}s" for c in manifest))
