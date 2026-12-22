#!/usr/bin/env python3
"""Gives a rebuilt sample the IDs of the last released one, so importing it updates the application instead of adding a second.

keep_ids.py OLD.zip NEW.zip    rewrites NEW.zip in place

Objects are matched by kind and name, then the IDs inside each pair by their place in the text around them.
IDs of things that are really new stay as they are."""
import difflib, io, re, sys, zipfile

ID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")

def read(path):
    z = zipfile.ZipFile(path)
    return [(i, z.read(i)) for i in z.infolist()]

def title(name, text):
    """What stays the same between two builds of one object."""
    kind = name.split("/")[0]
    inner = re.search(r"</?versionUuid>.*?<(\w+)", text, re.S)
    label = re.search(r"<(?:\w+:)?name>(.*?)</(?:\w+:)?name>", text, re.S) or re.search(r"\bname=\"([^\"]*)\"", text)
    return kind, inner and inner[1], label and label[1]

def pairs(old, new):
    """IDs at the same place of two texts whose IDs are hidden."""
    def parts(text):
        lines = re.split(r"(?<=>)", text)
        return [ID.sub("#", x) for x in lines], [ID.findall(x) for x in lines]
    (a, ia), (b, ib) = parts(old), parts(new)
    for i, j, n in difflib.SequenceMatcher(None, a, b, autojunk=False).get_matching_blocks():
        for k in range(n): yield from zip(ib[j + k], ia[i + k])

def main(old_path, new_path):
    old, new = read(old_path), read(new_path)
    text = lambda files: {i.filename: d.decode("utf-8") for i, d in files if i.filename.endswith((".xml", ".xsd"))}
    a, b = text(old), text(new)
    named = lambda files: {title(n, t): (n, t) for n, t in files.items()}
    na, nb = named(a), named(b)
    assert len(na) == len(a) and len(nb) == len(b), "two objects share a kind and name"
    votes, ids = {}, {}
    for key in na.keys() & nb.keys():
        (fa, ta), (fb, tb) = na[key], nb[key]
        for x, y in zip(ID.findall(fb), ID.findall(fa)): ids[x] = y
        for x, y in pairs(ta, tb): votes.setdefault(x, {}).setdefault(y, 0); votes[x][y] += 1
    taken = set(ids.values())
    for x, seen in sorted(votes.items(), key=lambda v: -max(v[1].values())):
        if x in ids: continue
        best = max(seen, key=seen.get)
        if best not in taken: ids[x] = best; taken.add(best)
    # Web addresses of records and the application start as the first six characters of the ID
    short = {x[:6]: y[:6] for x, y in ids.items()}
    def swap(s):
        s = re.sub(r"(<(?:\w+:)?url(?:Stub|Identifier)>)([0-9a-f]{6})(</)", lambda m: m[1] + short.get(m[2], m[2]) + m[3], s)
        return ID.sub(lambda m: ids.get(m[0], m[0]), s)
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        for i, d in new:
            try: d = swap(d.decode("utf-8")).encode()
            except UnicodeDecodeError: pass
            info = zipfile.ZipInfo(swap(i.filename), i.date_time); info.compress_type = zipfile.ZIP_DEFLATED; info.external_attr = i.external_attr
            z.writestr(info, d)
    open(new_path, "wb").write(out.getvalue())
    print("kept", len(na.keys() & nb.keys()), "objects; new:", sorted(k[2] for k in nb.keys() - na.keys()), "gone:", sorted(k[2] for k in na.keys() - nb.keys()))

main(*sys.argv[1:3])
