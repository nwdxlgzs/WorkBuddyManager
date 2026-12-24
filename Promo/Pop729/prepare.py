# Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
# SPDX-License-Identifier: AGPL-3.0-only
"""Prepare the local Pop 729 edit. Only the mix is needed by HyperFrames."""
from pathlib import Path
import hashlib
import os
import shutil
import subprocess
import wave

import numpy as np
import pyloudnorm as loud
from scipy.signal import resample_poly

HERE = Path(__file__).resolve().parent
SOURCE = HERE.parent / 'mixkit-pop-track-03-729.mp3'  # User-supplied licensed local file
ASSETS = HERE / 'assets'
RATE = 48000
DURATION = 33
BPM = 109


def prepare_music():
    if hashlib.sha256(SOURCE.read_bytes()).hexdigest() != '0bb90793c71a07e6d698afdd434b32ffb4fe93dbbdb0577d3e71a4de80b0337b':
        raise ValueError('The soundtrack is different from the cut sheet.')
    ffmpeg = os.environ.get('HYPERFRAMES_FFMPEG_PATH') or shutil.which('ffmpeg')
    if not ffmpeg:
        import imageio_ffmpeg
        ffmpeg = imageio_ffmpeg.get_ffmpeg_exe()
    raw = subprocess.check_output([ffmpeg, '-v', 'error', '-nostdin', '-i', str(SOURCE), '-map', '0:a:0',
                                   '-vn', '-ac', '2', '-ar', str(RATE), '-f', 'f32le', '-'])
    original = np.frombuffer(raw, '<f4').reshape(-1, 2)
    # Keep the opening and the written ending. Skip exactly 28 measures.
    # This splice is between transients at a shared phase of the two grooves.
    n = RATE * DURATION
    skip = round(28 * 4 * 60 / BPM * RATE)
    result = original[:n].astype(np.float64)
    last = original[skip:skip+n].astype(np.float64)
    lo, hi = (round(t*RATE) for t in (9.4492, 9.5692))
    a, b = result[lo:hi], last[lo:hi]
    rho = (a*b).sum() / np.sqrt((a*a).sum()*(b*b).sum())
    if rho < .68:
        raise ValueError('Check MP3 delay before mixing.')
    u = (.5-.5*np.cos(np.linspace(0, np.pi, hi-lo)))[:, None]
    result[lo:hi] = ((1-u)*a + u*b) / np.sqrt(1-2*(1-rho)*u*(1-u))
    result[hi:] = last[hi:]
    # Headroom for the first kick, a quieter read at the HTML close-up, a clean tail.
    contour = [(0, 2.6), (2.2, 2.3), (4.36, 0), (8.68, 0), (9.7, .65), (13.2, .15),
               (17.5, .12), (20.6, -.3), (22.1, -1.45), (24.2, -.15), (26.5, .35),
               (28.6, .2), (30.4, .9), (33, .9)]
    for (t0, left), (t1, right) in zip(contour, contour[1:]):
        i, j = round(t0*RATE), round(t1*RATE)
        f = .5-.5*np.cos(np.linspace(0, np.pi, j-i))
        result[i:j] *= (10**((left+(right-left)*f)/20))[:, None]
    result[:2400] *= (.5-.5*np.cos(np.linspace(0, np.pi, 2400)))[:, None]
    result[-26400:] *= (.5+.5*np.cos(np.linspace(0, np.pi, 26400)))[:, None]
    meter = loud.Meter(RATE)
    peak = 20*np.log10(np.max(np.abs(resample_poly(result, 4, 1, axis=0))))
    gain = min(-15 - meter.integrated_loudness(result), -1.95 - peak)
    result *= 10**(gain/20)
    print(f'Mix: {meter.integrated_loudness(result):.2f} LUFS, {peak+gain:.2f} dBTP, splice correlation {rho:.3f}')
    tmp = ASSETS / 'score.tmp'
    with wave.open(str(tmp), 'wb') as dst:
        dst.setparams((2, 2, RATE, 0, 'NONE', 'not compressed'))
        dst.writeframes(np.rint(result * 32767).astype('<i2').tobytes())
    tmp.replace(ASSETS / 'score.wav')


if __name__ == '__main__':
    ASSETS.mkdir(exist_ok=True)
    common = HERE.parent / 'Continuity' / 'assets'
    for name in ('gsap.min.js', 'manrope.woff2', 'OFL-Manrope.txt', 'mock-tasks.png',
                 'mock-night.jpg', 'mock-preview.png', 'silk.jpg', 'night.jpg', 'fold.jpg',
                 'mark.mp4', 'vault.mp4', 'ten.mp4', 'sign.mp4'):
        shutil.copyfile(common / name, ASSETS / name)
    shutil.copyfile(HERE.parents[1] / 'docs' / 'mock-html.png', ASSETS / 'mock-html.png')
    prepare_music()
