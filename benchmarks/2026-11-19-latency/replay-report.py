#!/usr/bin/env python3
"""Summarize real-time replay, including failed append-only commitments."""
import argparse
import json
from pathlib import Path
import statistics as stats
from benchmark import edits, words


def main():
    p = argparse.ArgumentParser()
    p.add_argument('results', type=Path)
    a = p.parse_args()
    rows = [json.loads(line) for line in (a.results / 'replay.jsonl').read_text().splitlines()]
    identities = [(r['engine'], r['clip'], r['cadence']) for r in rows]
    if len(identities) != len(set(identities)):
        raise RuntimeError('Duplicate replay identities: use separate result directories')
    manifest = a.results / 'manifest.json'
    if not manifest.exists() and (a.results / 'config.json').exists():
        manifest = Path(json.loads((a.results / 'config.json').read_text())['corpus']) / 'manifest.json'
    references = {c['id']: c['reference'] for c in json.loads(manifest.read_text())} if manifest.exists() else {}
    table = ['| Engine | Clip | Update s | First stable s | Final wait ms¹ | Recognition time / audio | Committed WER | Final ASR WER | Revisions² | Final conflict | Exact phrases |',
             '|---|---|---:|---:|---:|---:|---:|---:|---:|---|---:|']
    for r in rows:
        first = '—' if r['first_stable_s'] is None else f"{r['first_stable_s']:.2f}"
        exact = sum(phrase['committed_at'] is not None for phrase in r['phrases'])
        asr = edits(words(references[r['clip']]), words(r['final_hypothesis'])) if r['clip'] in references else None
        asr_wer = f"{100 * asr['wer']:.1f}%" if asr else '—'
        table.append(f"| {r['engine']} | {r['clip']} | {r['cadence']:g} | {first} | "
                     f"{r.get('final_wait_after_speech_ms', r['final_wait_ms']):.0f} | "
                     f"{100 * r['compute_fraction']:.0f}% | {100 * r['wer']:.1f}% | {asr_wer} | "
                     f"{r['conflicts']} | {r['final_conflict']} | {exact}/{len(r['phrases'])} |")
    table += ['', '¹ Timed files: from the last synthesized phrase end, including the 300 ms trailing input silence. ',
              'Other files: from end-of-input; the exact speech endpoint is not measured.',
              'A fast final response with a final conflict is a failure, not successful finalization.',
              '', '² Number of prediction events contradicting committed words; repeated events may refer to the same revision.',
              '', 'First stable text means confirmed by the prototype policy, not proven correct. ',
              'Exact-phrase delays are available in replay.jsonl; incorrect phrases are excluded, not assigned a fast delay.']
    summary = {}
    for engine in dict.fromkeys(r['engine'] for r in rows):
        for cadence in sorted(set(r['cadence'] for r in rows)):
            group = [r for r in rows if r['engine'] == engine and r['cadence'] == cadence]
            if not group:
                continue
            delays = [p['delay_ms'] for r in group for p in r['phrases'] if p['delay_ms'] is not None]
            summary[f'{engine}@{cadence:g}'] = dict(
                cases=len(group), final_conflicts=sum(r['final_conflict'] for r in group),
                mean_compute_fraction=stats.mean(r['compute_fraction'] for r in group),
                first_stable_median_s=stats.median(r['first_stable_s'] for r in group if r['first_stable_s'] is not None)
                    if any(r['first_stable_s'] is not None for r in group) else None,
                exact_phrases=len(delays), phrases=sum(len(r['phrases']) for r in group),
                median_exact_phrase_delay_ms=stats.median(delays) if delays else None)
    (a.results / 'tables.md').write_text('\n'.join(table) + '\n')
    (a.results / 'summary.json').write_text(json.dumps(summary, indent=2) + '\n')
    print('\n'.join(table))


if __name__ == '__main__':
    main()
