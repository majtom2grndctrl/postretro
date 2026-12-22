"""Fixed background load: one busy process per logical core until killed.
Usage: cpu_load.py [processes]"""
import multiprocessing as mp, os, sys
def spin():
    x = 1
    while True: x = (x * 1103515245 + 12345) & 0x7FFFFFFF
if __name__ == "__main__":
    n = int(sys.argv[1]) if len(sys.argv) > 1 else os.cpu_count()
    workers = [mp.Process(target=spin) for _ in range(n)]
    for w in workers: w.start()
    print(f"load: {n} processes", flush=True)
    for w in workers: w.join()
