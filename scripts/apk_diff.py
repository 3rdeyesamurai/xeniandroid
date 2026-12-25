#!/usr/bin/env python3
"""apk_diff.py A.apk B.apk : explain WHY two unsigned APKs differ (entry order, timestamps, CRC, size, extra fields)."""
import sys, zipfile, hashlib
a, b = (zipfile.ZipFile(p) for p in sys.argv[1:3])
ia, ib = a.infolist(), b.infolist()
na, nb = [i.filename for i in ia], [i.filename for i in ib]
rc = 0
if na != nb:
    rc = 1; print("ENTRY ORDER/NAMES differ"); print("  only in A:", sorted(set(na) - set(nb))[:10]); print("  only in B:", sorted(set(nb) - set(na))[:10])
    if sorted(na) == sorted(nb): print("  same set, different order (-> isReproducibleFileOrder / dex / resource ordering)")
db = {i.filename: i for i in ib}
for i in ia:
    j = db.get(i.filename)
    if not j: continue
    d = []
    if i.date_time != j.date_time: d.append(f"mtime {i.date_time} vs {j.date_time}")
    if i.CRC != j.CRC: d.append(f"CRC {i.CRC:08x} vs {j.CRC:08x} (CONTENT differs)")
    if i.file_size != j.file_size: d.append(f"size {i.file_size} vs {j.file_size}")
    if i.compress_type != j.compress_type: d.append("compress_type")
    if i.extra != j.extra: d.append("extra field")
    if i.external_attr != j.external_attr: d.append(f"unix mode {i.external_attr>>16:o} vs {j.external_attr>>16:o}")
    if d: rc = 1; print(f"DIFF {i.filename}: " + "; ".join(d))
print("IDENTICAL entry metadata+content" if rc == 0 else "DIFFERENCES FOUND"); sys.exit(rc)
