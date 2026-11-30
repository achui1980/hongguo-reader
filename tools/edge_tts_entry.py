"""Frozen Edge TTS entry point for the desktop reader."""

import ssl
import sys

import edge_tts.communicate
import truststore
from edge_tts.util import main


if __name__ == "__main__":
    # edge-tts 7.3.1 creates its own SSL context. Use the OS trust store for
    # its connection, including locally trusted roots, with verification on.
    edge_tts.communicate._SSL_CTX = truststore.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    sys.stdin.reconfigure(encoding="utf-8")
    main()
