"""Плагин yt-dlp от FairSave: его ffmpeg и ffprobe открывают скачанное только как медиафайл.

Формат они узнают по содержимому, а содержимое — от сайта: манифест DASH под именем .mp4 заставил бы открыть
file://сервер/… — на Windows это SMB и хэш пароля. Настройкой yt-dlp этого не задать: ffprobe он зовёт без
дополнительных аргументов."""

import os
import subprocess

MEDIA_ONLY = ['-format_whitelist', '@MEDIA_FORMATS@']


def from_network(source):
    """Поток качает сам ffmpeg, и там манифест законен: свои протоколы ему задаёт download/args.rs. Бывает он и
    адресом data: — плейлистом, который извлекатель собрал сам."""
    return source.startswith('data:') or ('://' in source and not source.startswith('file:'))


def guarded(args):
    if not isinstance(args, (list, tuple)) or not args:
        return args
    program = os.path.splitext(os.path.basename(os.fspath(args[0])))[0].lower()
    if program == 'ffprobe':
        return [args[0], *MEDIA_ONLY, *args[1:]]
    if program != 'ffmpeg':
        return args
    out = []
    for arg, following in zip(args, [*args[1:], '']):
        if arg == '-i' and not from_network(following):
            out += MEDIA_ONLY
        out.append(arg)
    return out


original = subprocess.Popen.__init__


def init(self, args, *rest, **kwargs):
    original(self, guarded(args), *rest, **kwargs)


subprocess.Popen.__init__ = init
