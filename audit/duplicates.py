"""Count surplus nonoverlapping exact line runs across production sources."""
import subprocess, sys, re

def files(ref):
    paths = subprocess.check_output(['git','ls-tree','-r','--name-only',ref,'apps/desktop/src','apps/desktop/src-tauri/src','crates'],text=True).splitlines()
    paths=[p for p in paths if p.endswith(('.rs','.tsx','.ts')) and
           not re.search(r'/tests?/|tests?\.rs$|/mock.ts$|/properties.rs$',p)]
    import io
    batch=io.BytesIO(subprocess.check_output(['git','cat-file','--batch'],
        input=''.join(f'{ref}:{p}\n' for p in paths).encode()))
    for p in paths:
        length=int(batch.readline().split()[-1])
        text=batch.read(length).decode()
        assert batch.read(1)==b'\n'
        yield p,re.split(r'#\[cfg\(test\)\]\s+mod tests\s*\{',text)[0].splitlines()

def duplicates(sources,window=12):
    index={}
    for path,lines in sources:
        pos=0
        while pos+window<=len(lines):
            key=tuple(s.strip() for s in lines[pos:pos+window])
            if key in index:
                origin,other,start=index[key]
                n=window
                while pos+n<len(lines) and start+n<len(other) and other[start+n].strip()==lines[pos+n].strip():
                    n+=1
                yield n,origin,start+1,path,pos+1
                pos+=n
            else:
                index[key]=path,lines,pos
                pos+=1

if __name__=='__main__':
    hits=sorted(duplicates(files(sys.argv[1] if len(sys.argv)>1 else 'HEAD')),reverse=True)
    print('surplus',sum(n for n,*_ in hits))
    for row in hits[:24]:print(*row)
