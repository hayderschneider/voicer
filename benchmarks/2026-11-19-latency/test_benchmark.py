"""Correctness checks for append-only commitments and benchmark scoring."""
import tempfile
from pathlib import Path
import unittest
from unittest.mock import patch

from benchmark import Agreement, edits, replay, words


class AgreementTests(unittest.TestCase):
    def test_two_updates_and_tail_holdback(self):
        a = Agreement()
        self.assertEqual(a.update('Please review these changes today')['added'], [])
        self.assertEqual(a.update('Please review these changes today')['added'], ['Please', 'review', 'these'])
        self.assertEqual(a.update('Please review these changes tomorrow', final=True)['committed'],
                         'Please review these changes tomorrow')

    def test_committed_revision_is_flagged_and_never_silently_rewritten(self):
        a = Agreement(holdback=0)
        a.update('Go to Berlin')
        a.update('Go to Berlin')
        result = a.update('Go to Bonn', final=True)
        self.assertTrue(result['conflict'])
        self.assertEqual(result['committed'], 'Go to Berlin')
        self.assertEqual(a.conflicts, 1)

    def test_case_and_punctuation_do_not_duplicate_words(self):
        a = Agreement(holdback=0)
        a.update('Hallo Welt')
        a.update('hallo Welt.')
        self.assertEqual(a.update('Hallo Welt. Guten Tag!', final=True)['committed'], 'hallo Welt. Guten Tag!')

    def test_deletions_insertions_and_unicode(self):
        self.assertEqual(edits(words('Änderungen prüfen heute'), words('Änderungen heute'))['deletions'], 1)
        self.assertEqual(edits(words('Go home'), words('Go back home'))['insertions'], 1)
        self.assertEqual(edits(words('Go home'), words('Go there'))['substitutions'], 1)

    def test_slow_worker_coalesces_input_and_finishes_tail(self):
        now = [0.0]
        ends = []

        class SlowWorker:
            name = 'fake'

            def run(self, case, begin=0, end=0):
                ends.append(end)
                now[0] += 1.5
                return dict(text='One two three four.', wall_ms=1500)

        with tempfile.TemporaryDirectory() as directory:
            with patch('benchmark.time.monotonic', side_effect=lambda: now[0]):
                with patch('benchmark.time.sleep', side_effect=lambda seconds: now.__setitem__(0, now[0] + seconds)):
                    result = replay(SlowWorker(), dict(id='clip', seconds=4.0, reference='One two three four.'),
                                    1.0, Path(directory))
        self.assertEqual(ends, [16000, 40000, 64000])
        self.assertEqual(result['word_errors'], 0)
        self.assertEqual(result['final_wait_ms'], 1500)

    def test_conflicting_final_decode_is_preserved_for_recovery(self):
        now = [0.0]

        class RevisingWorker:
            name = 'revising'

            def run(self, case, begin=0, end=0):
                text = 'I like red apples.' if end < 48000 else 'I love red apples.'
                now[0] += 0.05
                return dict(text=text, wall_ms=50)

        with tempfile.TemporaryDirectory() as directory:
            with patch('benchmark.time.monotonic', side_effect=lambda: now[0]):
                with patch('benchmark.time.sleep', side_effect=lambda seconds: now.__setitem__(0, now[0] + seconds)):
                    result = replay(RevisingWorker(), dict(id='revision', seconds=3.0, reference='I love red apples.'),
                                    1.0, Path(directory))
        self.assertTrue(result['final_conflict'])
        self.assertEqual(result['text'], 'I like')
        self.assertEqual(result['final_hypothesis'], 'I love red apples.')


if __name__ == '__main__':
    unittest.main()
