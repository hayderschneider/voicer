#!/usr/bin/env python3
"""Offline recognition and real-time replay. No microphone, desktop or app access."""
import argparse
import contextlib
import hashlib
import json
import os
from pathlib import Path
import re
import selectors
import statistics
import subprocess
import time


def words(text):
    return re.findall(r'[^\W_]+', text.lower(), re.UNICODE)


def edits(reference, hypothesis):
    """Return substitutions, deletions, insertions with deterministic tie-breaking."""
    previous = [(j, 0, 0, j) for j in range(len(hypothesis) + 1)]
    for i, a in enumerate(reference, 1):
        current = [(i, 0, i, 0)]
        for j, b in enumerate(hypothesis, 1):
            cost, s, d, ins = previous[j - 1]
            substitution = (cost + (a != b), s + (a != b), d, ins)
            cost, s, d, ins = previous[j]
            deletion = (cost + 1, s, d + 1, ins)
            cost, s, d, ins = current[-1]
            insertion = (cost + 1, s, d, ins + 1)
            current.append(min((substitution, deletion, insertion), key=lambda x: x[0]))
        previous = current
    cost, s, d, ins = previous[-1]
    return dict(word_errors=cost, substitutions=s, deletions=d, insertions=ins,
                reference_words=len(reference), wer=cost / max(1, len(reference)))


class Worker:
    def __init__(self, name, command, output):
        self.name = name
        self.log = (output / f'{name}.log').open('a')
        self.process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=self.log, text=True, bufsize=1,
                                        env={**os.environ, 'OMP_WAIT_POLICY': 'PASSIVE'})
        try:
            self.ready = self.receive()
            if not self.ready.get('ready'):
                raise RuntimeError(f'{name}: invalid ready response')
        except BaseException:
            self.close()
            raise

    def receive(self):
        with selectors.DefaultSelector() as selector:
            selector.register(self.process.stdout, selectors.EVENT_READ)
            if not selector.select(180):
                raise TimeoutError(f'{self.name}: no response for 180 seconds; see worker log')
        line = self.process.stdout.readline()
        if not line:
            raise RuntimeError(f'{self.name}: worker exited; see worker log')
        return json.loads(line)

    def run(self, case, begin=0, end=0):
        self.process.stdin.write(f"{case['id']}\t{case['language']}\t{case['path']}\t{begin}\t{end}\n")
        self.process.stdin.flush()
        result = self.receive()
        if result['id'] != case['id']:
            raise RuntimeError('Mismatched worker response')
        return result

    def close(self):
        if self.process.poll() is None:
            self.process.stdin.close()
            try:
                self.process.wait(timeout=15)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        self.process.stdout.close()
        self.log.close()


class Agreement:
    """Append-only two-update agreement; never silently rewrite committed words."""
    def __init__(self, holdback=2):
        self.previous = []
        self.committed = []
        self.keys = []
        self.conflicts = 0
        self.holdback = holdback

    @staticmethod
    def tokens(text):
        # Keep original whitespace-delimited words for display, normalize comparison only.
        raw = text.split()
        return [token for token in raw if words(token)]

    def update(self, text, final=False):
        raw = self.tokens(text)
        current = [words(token) for token in raw]
        if current[:len(self.keys)] != self.keys:
            self.conflicts += 1
            self.previous = current
            return dict(added=[], conflict=True, committed=' '.join(self.committed), tentative=text)
        count = len(current) if final else 0
        if not final:
            for a, b in zip(self.previous, current):
                if a != b:
                    break
                count += 1
            count = max(len(self.keys), count - self.holdback)
        added = raw[len(self.keys):count]
        self.committed.extend(added)
        self.keys = current[:len(self.committed)]
        self.previous = current
        return dict(added=added, conflict=False, committed=' '.join(self.committed),
                    tentative=' '.join(raw[len(self.committed):]))


def corpus(path):
    cases = json.loads((path / 'manifest.json').read_text())
    for case in cases:
        case['path'] = str((path / case['wav']).resolve())
        with open(case['path'], 'rb') as stream:
            if hashlib.file_digest(stream, 'sha256').hexdigest() != case['sha256']:
                raise RuntimeError(f"Corpus hash mismatch: {case['id']}")
    return cases


def write_json(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + '\n')


def offline(workers, cases, repeats, output):
    rows = []
    names = list(workers)
    with (output / 'offline.jsonl').open('w') as log:
        for repeat in range(repeats):
            offset = repeat % len(cases)
            rotated = cases[offset:] + cases[:offset]
            for index, case in enumerate(rotated):
                # Clips rotate too: use 2*repeat so each individual clip's
                # engine order changes, rather than cancelling that rotation.
                shift = (index + 2 * repeat) % len(names)
                for name in names[shift:] + names[:shift]:
                    row = workers[name].run(case)
                    row.update(engine=name, clip=case['id'], repeat=repeat, seconds=case['seconds'])
                    row.update(edits(words(case['reference']), words(row['text'])))
                    rows.append(row)
                    log.write(json.dumps(row, ensure_ascii=False) + '\n')
                    log.flush()
                print(f"Round {repeat + 1}/{repeats}: {case['id']}", flush=True)
    summary = {}
    table = ['| Engine | Mean ms | Corpus WER | Deletions |', '|---|---:|---:|---:|']
    for name in names:
        group = [r for r in rows if r['engine'] == name]
        clips = {}
        for case in cases:
            runs = [r for r in group if r['clip'] == case['id']]
            clips[case['id']] = dict(median_ms=statistics.median(r['wall_ms'] for r in runs),
                                      min_ms=min(r['wall_ms'] for r in runs), max_ms=max(r['wall_ms'] for r in runs),
                                      mean_encode_ms=statistics.mean(r['encode_ms'] for r in runs),
                                      mean_decode_ms=statistics.mean(r['decode_ms'] for r in runs),
                                      wer=statistics.mean(r['wer'] for r in runs),
                                      transcripts=sorted(set(r['text'].strip() for r in runs)))
        summary[name] = dict(runs=len(group), mean_ms=statistics.mean(r['wall_ms'] for r in group),
                             wer=sum(r['word_errors'] for r in group) / sum(r['reference_words'] for r in group),
                             deletions=sum(r['deletions'] for r in group), startup=workers[name].ready, clips=clips)
        s = summary[name]
        table.append(f"| {name} | {s['mean_ms']:.1f} | {100 * s['wer']:.1f}% | {s['deletions']} |")
    table += ['', '| Clip | ' + ' | '.join(names) + ' |', '|---|' + '---:|' * len(names)]
    for case in cases:
        table.append('| ' + case['id'] + ' | ' + ' | '.join(f"{summary[n]['clips'][case['id']]['median_ms']:.1f}" for n in names) + ' |')
    write_json(output / 'offline-summary.json', summary)
    (output / 'offline-tables.md').write_text('\n'.join(table) + '\n')
    print('\n'.join(table))


def replay(worker, case, cadence, output):
    """Real wall-clock replay with one in-flight decode and latest-audio coalescing.

    The screening prototype uses a bounded utterance buffer (<=45 seconds), not
    native model streaming. Each update re-encodes that prefix, including final.
    This deliberately exposes compute overhead before a production integration.
    """
    if case['seconds'] > 45:
        raise ValueError('Replay prototype accepts utterances up to 45 seconds')
    agreement = Agreement()
    start = time.monotonic()
    deadline = cadence
    events = []
    total = round(case['seconds'] * 16000)
    latest = 0
    first_stable = None
    compute_ms = 0
    while latest < total:
        remaining = deadline - (time.monotonic() - start)
        if remaining > 0:
            time.sleep(remaining)
        request_at = time.monotonic() - start
        latest = min(total, int(request_at * 16000))
        row = worker.run(case, end=latest)
        done_at = time.monotonic() - start
        final = latest == total
        event = agreement.update(row['text'], final=final)
        event.update(engine=worker.name, clip=case['id'], cadence=cadence, request_at=request_at,
                     done_at=done_at, audio_end=latest / 16000, final=final,
                     input_lag_ms=max(0, min(done_at, case['seconds']) - latest / 16000) * 1000,
                     wall_ms=row['wall_ms'], hypothesis=row['text'])
        events.append(event)
        compute_ms += row['wall_ms']
        if event['added'] and first_stable is None:
            first_stable = done_at
        # Drop overdue update ticks, rather than queue stale audio or duplicate work.
        now = time.monotonic() - start
        deadline = min(case['seconds'], max(deadline + cadence, now))
    text = ' '.join(agreement.committed)
    result = dict(engine=worker.name, clip=case['id'], cadence=cadence, calls=len(events),
                  first_stable_s=first_stable, final_wait_ms=max(0, events[-1]['done_at'] - case['seconds']) * 1000,
                  compute_ms=compute_ms, compute_fraction=compute_ms / (case['seconds'] * 1000),
                  max_input_lag_ms=max(e['input_lag_ms'] for e in events), conflicts=agreement.conflicts,
                  final_conflict=events[-1]['conflict'], text=text,
                  final_hypothesis=events[-1]['hypothesis'],
                  **edits(words(case['reference']), words(text)))
    if case.get('phrases'):
        result['final_wait_after_speech_ms'] = max(0, events[-1]['done_at'] - case['phrases'][-1]['end']) * 1000
    phrase_delays = []
    for phrase in case.get('phrases', []):
        phrase_words = words(phrase['text'])
        committed_at = None
        for event in events:
            committed_words = words(event['committed'])
            if any(committed_words[i:i + len(phrase_words)] == phrase_words
                   for i in range(len(committed_words) - len(phrase_words) + 1)):
                committed_at = event['done_at']
                break
        phrase_delays.append(dict(**phrase, committed_at=committed_at,
                                  delay_ms=None if committed_at is None else (committed_at - phrase['end']) * 1000))
    result['phrases'] = phrase_delays
    with (output / 'replay-events.jsonl').open('a') as stream:
        for event in events:
            stream.write(json.dumps(event, ensure_ascii=False) + '\n')
    with (output / 'replay.jsonl').open('a') as stream:
        stream.write(json.dumps(result, ensure_ascii=False) + '\n')
    print(json.dumps(result, ensure_ascii=False), flush=True)
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('config', type=Path)
    parser.add_argument('--mode', choices=['offline', 'replay'], default='offline')
    parser.add_argument('--repeats', type=int, default=4)
    parser.add_argument('--engines', nargs='+')
    parser.add_argument('--clips', nargs='+')
    parser.add_argument('--cadences', nargs='+', type=float, default=[2.0])
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    if args.repeats < 1 or any(c <= 0 for c in args.cadences):
        parser.error('repeats and cadences must be positive')
    config = json.loads(args.config.read_text())
    cases = corpus(Path(config['corpus']))
    if args.clips:
        known = {c['id'] for c in cases}
        if set(args.clips) - known:
            parser.error('Unknown clip')
        cases = [c for c in cases if c['id'] in args.clips]
    engines = config['engines']
    if args.engines:
        engines = {name: engines[name] for name in args.engines}
    args.output.mkdir(parents=True, exist_ok=True)
    with contextlib.ExitStack() as cleanup:
        workers = {}
        for name, command in engines.items():
            print(f'Loading {name}', flush=True)
            worker = Worker(name, command, args.output)
            cleanup.callback(worker.close)
            workers[name] = worker
        write_json(args.output / f'{args.mode}-startup.json', {n: w.ready for n, w in workers.items()})
        if args.mode == 'offline':
            offline(workers, cases, args.repeats, args.output)
        else:
            for cadence in args.cadences:
                for case in cases:
                    for worker in workers.values():
                        replay(worker, case, cadence, args.output)


if __name__ == '__main__':
    main()
