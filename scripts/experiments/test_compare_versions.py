import unittest

if __package__:
    from .compare_versions import contrast, exact, holm
else:
    from compare_versions import contrast, exact, holm


class VersionComparison(unittest.TestCase):
    def test_ties_and_unequal_discordant_pairs(self):
        self.assertEqual(exact(0, 0), 1.0)
        self.assertEqual(exact(6, 0), 0.03125)
        self.assertEqual(exact(1, 5), exact(5, 1))
        self.assertEqual(holm(dict(a=0.01, b=0.012, c=0.02, d=1)),
                         dict(a=0.04, b=0.04, c=0.04, d=1))

    def test_blocks_preserve_template_correlations_and_scale(self):
        cases = [dict(family="A", domain=domain) for domain in (1, 2) for _ in range(5)]
        result = contrast([2] * 5 + [0] * 5, cases, 2)
        self.assertEqual(result["delta"], 0.5)
        self.assertEqual(result["block_ci95"], [0, 1])
        self.assertGreater(result["ci95"][0], 0)
        with self.assertRaises(ValueError):
            contrast([1] * 9, cases[:-1])
        with self.assertRaises(ValueError):
            contrast([1] * 5, cases)
