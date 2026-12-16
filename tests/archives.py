"""Build the shared ZIP corpus for the browser and C clients."""
from pathlib import Path
from sys import argv
from zipfile import ZIP_DEFLATED, ZipFile

dest = Path(argv[2])
dest.mkdir(parents=True, exist_ok=True)
for folder in sorted((Path(argv[1]) / 'fixtures').iterdir()):
    if folder.is_dir():
        with ZipFile(dest / (folder.name + '.zip'), 'w', ZIP_DEFLATED) as archive:
            for path in sorted(folder.rglob('*')):
                if path.is_file():
                    archive.write(path, path.relative_to(folder))

