"""Offline unit tests for scripts/release_verify.py (run: python3 -m unittest discover -s scripts -p 'test_release_verify.py')."""
import io
import os
import sys
import unittest
import urllib.error

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import release_verify as rv  # noqa: E402

URL = "https://github.com/shinycake/quill/releases/download/v1.2.3/SHA256SUMS.txt.sig"


def http_error(code):
    return urllib.error.HTTPError(URL, code, "error", {}, io.BytesIO())


class Server:
    """Answers each request with the next queued error, then the body."""

    def __init__(self, *errors):
        self.errors = list(errors)
        self.requests = 0

    def __call__(self, req, timeout):
        self.requests += 1
        if self.errors:
            raise self.errors.pop(0)
        return io.BytesIO(b"signature")


class Fetch(unittest.TestCase):
    def setUp(self):
        self.waits = []

    def fetch(self, server):
        return rv.fetch(URL, open_url=server, wait=self.waits.append)

    def test_server_error_then_success_reads_the_file(self):
        server = Server(http_error(500), urllib.error.URLError("reset"))
        self.assertEqual(self.fetch(server), b"signature")
        self.assertEqual(server.requests, 3)

    def test_lasting_server_error_is_reported(self):
        server = Server(*[http_error(502)] * 10)
        with self.assertRaises(urllib.error.HTTPError):
            self.fetch(server)
        self.assertEqual(server.requests, len(rv.FETCH_WAITS) + 1)

    def test_missing_file_fails_at_once(self):
        server = Server(http_error(404))
        with self.assertRaises(urllib.error.HTTPError):
            self.fetch(server)
        self.assertEqual(server.requests, 1)
        self.assertEqual(self.waits, [])


if __name__ == "__main__":
    unittest.main()
