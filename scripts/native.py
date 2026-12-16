"""Test and archive the native release build on its target host."""
import ctypes
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from zipfile import ZipFile


def bundle(target, name):
    host = subprocess.check_output(['rustc', '-vV'], text=True).splitlines()
    if 'host: ' + target not in host:
        raise RuntimeError(f'Expected {target}, got {host}')
    subprocess.run(['cargo', 'build', '--locked', '--release', '--target', target], check=True)
    build = Path('target', target, 'release')
    if sys.platform == 'win32':
        cli = 'elearning-parser.exe'
        libraries = ['elearning_parser.dll', 'elearning_parser.dll.lib', 'elearning_parser.lib']
    else:
        cli = 'elearning-parser'
        ext = 'dylib' if sys.platform == 'darwin' else 'so'
        libraries = ['libelearning_parser.' + ext, 'libelearning_parser.a']
    with tempfile.TemporaryDirectory() as tmp:
        stage = Path(tmp, 'stage')
        shutil.copytree('include', stage / 'include')
        for path in [Path('LICENSE'), Path('NOTICE'), build / cli, *(build / lib for lib in libraries)]:
            shutil.copy2(path, stage)
        archive = shutil.make_archive(str(Path('dist', 'elearning-parser-' + name)),
                                      'zip' if os.name == 'nt' else 'gztar', stage)
        unpacked = Path(tmp, 'test')
        shutil.unpack_archive(archive, unpacked)
        sample = Path(tmp, 'course.zip')
        with ZipFile(sample, 'w') as course:
            course.writestr('imsmanifest.xml', """<manifest identifier="demo">
<metadata><schemaversion>1.2</schemaversion></metadata>
<organizations><organization identifier="org"><title>Native</title>
<item identifier="i" identifierref="r"/></organization></organizations>
<resources><resource identifier="r" href="index.html" scormtype="sco"/></resources>
</manifest>""")
            course.writestr('index.html', 'Course')
        # Load in a child so Windows releases the DLL before temporary cleanup.
        subprocess.run([sys.executable, __file__, 'check', str(unpacked / cli),
                        str(unpacked / libraries[0]), str(sample)], check=True)


def check(cli, library, sample):
    lib = ctypes.CDLL(library)
    lib.elk_parse_zip.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.c_uint32]
    lib.elk_parse_zip.restype = ctypes.c_void_p
    lib.elk_free.argtypes = [ctypes.c_void_p]
    lib.elk_free.restype = None
    data = Path(sample).read_bytes()
    for protocol, flags in [(3, ['--summary']), (4, [])]:
        output = subprocess.check_output([cli, *flags, sample]).rstrip(b'\r\n')
        if protocol == 3 and json.loads(output)['moduleType'] != 'SCORM_12':
            raise ValueError('Unexpected module type')
        result = lib.elk_parse_zip(data, len(data), protocol)
        try:
            if not result or ctypes.string_at(result) != output:
                raise ValueError(f'Native CLI and C ABI differ for protocol {protocol}')
        finally:
            lib.elk_free(result)


if __name__ == '__main__':
    if sys.argv[1] == 'check':
        check(*sys.argv[2:])
    else:
        bundle(*sys.argv[1:])
