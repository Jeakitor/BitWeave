"""Archives written in format version 1, before version 2 existed. They must stay readable forever.

Do not regenerate these: they are the proof that old files still open.
"""

import base64
import hashlib
import unittest

from bitweave import engine
from bitweave.archive import unpack

# name -> (SHA-256 of the original, codec of each block, archive)
SAMPLES = {
    "empty": ("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        [], """
        QldWAAEAAAEAAAAAAAAAAAAAAAAA47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=
        """),
    "one_byte": ("2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881",
        [0], """
        QldWAAEAAAEAAQAAAAAAAAABAAAALXEWQrcmsEQBYnyp+6wy9chTD7GQPMTbAiWHF5IaSIEAAQAAAHg=
        """),
    "huffman_lzw_raw": ("6a296fb4d48a1f92e34e8c4c0e2d853613ee0116bd65c01ab8630bec8321a954",
        [1, 2, 0], """
        QldWAAEABAAAZAgAAAAAAAADAAAAailvtNSKH5LjToxMDi2FNhPuARa9ZcAauGML7IMhqVQBKAEAAAAAAAAAAAAA
        AAAAAHgAAAAAAAAAAAAAAAAAAAAAAAAAAgICAgAIAAAmg03Yuo5Nu3fA2Za7+P6OTzR8iftIGDfWquYehiiZoLWV
        ZcpMGF3G0I8e0dVcP3y6UJzv4hp5d0s/yxZcAPJWkSkG3lZkoX31O+ogwMM77OixsC1VLYumwuYSS2eQUXNn5ttC
        vBL3WDWhUthjzfa36FqKOMapQulcjVtxDgboShz9q52jmSKbzhC3jun90AGmXTloDEBAEFhTBJCd0eS4ACzfxscW
        yu1NSpSHg73lHIICgye4DDMTr2TsmFKaHUDvuf3fcJolaRQ79Fp19MKA38BSE1GvD7kL2+YLldxn+KWyb4x19UcA
        rscVgzOgw85HQHD8dkbmbLzxDcP6ySZWAsYAAAAEIGkHQFcGUGEHYGUCAQAQIQQQYQgQEQMQUQcQkQ8QwRIQsREQ
        4RYQ0QoRARoRMRcRsRQRgRwRUSMSISESAR8R4R0RkSQScSoS0SkSwSYTESUSgSsTUS8TMTcS4TITYTATsTQTwTgT
        0TkT4ToT8UgUcUoUYUwUUU4UQVAUMVIUIVQUEVYUAVgUkU0VEVUVkUsU8VMVcVoWAV0WMVwWIV8WcV4VsWEWsWQW
        gWwWUWkW0WYXQXMXIXEXAW8W4WoXUXgXsX4XoQsAZAAAANwIAvsM7h+5epmn72NPEVhvOrjce6bAsJ1f0dUchmJX
        w1FrSRTR4vm4NQr6bj0vTIycDkVhYq8uqauIH6I6IZqX4DSAy2qnOJN2crsV99T+H6ZMV5P3lbqD6DCl/qWlP2ve
        Skg=
        """),
}


class TestVersion1(unittest.TestCase):
    def test_old_archives_still_open(self):
        for name, (digest, codecs, text) in SAMPLES.items():
            with self.subTest(name):
                archive = base64.b64decode(text)
                self.assertEqual(archive[4], 1)
                self.assertEqual([codec for codec, _ in unpack(archive)[1]], codecs)
                self.assertEqual(hashlib.sha256(engine.decompress(archive)).hexdigest(), digest)


if __name__ == "__main__":
    unittest.main()
