#!/usr/bin/env python3
"""omnimea-acp: the ACP agents Omnimea runs on this host, for other agents and scripts.

  omnimea-acp list [--json]                       the running agents (id, agent, busy, folder, title)
  omnimea-acp read ID [--last N] [--tools] [--json]   the conversation (last N messages, 20 by default)
  omnimea-acp send ID TEXT... [--wait] [--now] [--from NAME] [--timeout S]
                                                  a message to the agent, as from another device:
                                                  every device on it sees it; waits for a turn under
                                                  way to end first (--now: not); --wait prints the answer
  omnimea-acp wait ID [--timeout S]               until the agent is not at work

ID is the start of an agent's id from `list` (4 characters or more), or `self`: the agent this runs
in, when Omnimea started it. Written by Omnimea (rewritten when it starts or joins an agent).
"""
import argparse, json, os, random, shutil, sys, time

ROOT = os.path.expanduser('~/.cache/omnimea/acp')
CLI_ID_BASE = 3 << 51  # above the devices' and the wake-ups' request ids, below 2^53


def die(msg, code=1):
    print('omnimea-acp: ' + msg, file=sys.stderr)
    sys.exit(code)


def alive(d):
    try:
        os.kill(int(open(os.path.join(d, 'pid')).read().strip()), 0)
        return True
    except (OSError, ValueError):
        return False


def agents():
    out = []
    for k in sorted(os.listdir(ROOT)) if os.path.isdir(ROOT) else []:
        d = os.path.join(ROOT, k)
        try:
            meta = json.loads(open(os.path.join(d, 'meta'), encoding='utf-8').read())
        except (OSError, ValueError):
            continue
        if alive(d):
            out.append((k, d, meta))
    return out


def find(ident):
    if ident == 'self':
        ident = os.environ.get('OMNIMEA_ACP_SELF', '')
        if not ident:
            die('not run by an agent Omnimea started (no OMNIMEA_ACP_SELF)')
    if len(ident) < 4:
        die('give at least 4 characters of the id')
    hits = [a for a in agents() if a[0].startswith(ident)]
    if not hits:
        die('no running agent ' + ident)
    if len(hits) > 1:
        die('more than one agent starts with ' + ident)
    return hits[0]


def lines(d, start=0):
    with open(os.path.join(d, 'out'), 'rb') as f:
        f.seek(start)
        data = f.read()
    pos = start
    for raw in data.split(b'\n')[:-1]:
        pos += len(raw) + 1
        try:
            yield pos, json.loads(raw)
        except ValueError:
            continue


def text_of(update):
    c = update.get('content')
    if isinstance(c, dict):
        return c.get('text') or ''
    if isinstance(c, list):
        return ''.join(x.get('text') or '' for x in c if isinstance(x, dict))
    return update.get('text') or ''


def scan(d, start=0):
    """Messages [{role, text, by?}], prompts still open, the title, and the end offset."""
    msgs, open_ids, title, end = [], [], '', start

    def add(role, text, by=None):
        if msgs and msgs[-1]['role'] == role == 'agent':
            msgs[-1]['text'] += text
        else:
            m = {'role': role, 'text': text}
            if by:
                m['by'] = by
            msgs.append(m)

    for end, v in lines(d, start):
        said = v.get('said')
        if isinstance(said, dict):
            if said.get('method') == 'session/prompt':
                open_ids.append(str(said.get('id')))
                prompt = (said.get('params') or {}).get('prompt') or []
                by = v.get('by', '')
                # A device's own token is no name; a wake-up and this tool's senders are told.
                add('user', '\n'.join(b.get('text', '') for b in prompt if isinstance(b, dict)),
                    by if by == 'wake' or str(by).startswith('cli:') else None)
            continue
        if 'method' not in v and 'id' in v:
            i = str(v['id'])
            if i in open_ids:
                open_ids.remove(i)
            continue
        if v.get('method') == 'session/request_permission':
            t = ((v.get('params') or {}).get('toolCall') or {}).get('title') or 'permission'
            add('tool', '? asks: ' + t)
            continue
        u = (v.get('params') or {}).get('update') or {}
        kind = u.get('sessionUpdate')
        if kind == 'agent_message_chunk':
            add('agent', text_of(u))
        elif kind == 'user_message_chunk':
            add('user', text_of(u))
        elif kind == 'tool_call' and u.get('title'):
            add('tool', u['title'])
        elif kind == 'session_info_update' and u.get('title'):
            title = u['title']
    return msgs, open_ids, title, end


def cmd_list(a):
    rows = []
    for k, d, meta in agents():
        _, open_ids, title, _ = scan(d)
        clients = 0
        for f in os.listdir(os.path.join(d, 'c')) if os.path.isdir(os.path.join(d, 'c')) else []:
            try:
                os.kill(int(open(os.path.join(d, 'c', f)).read().strip()), 0)
                clients += 1
            except (OSError, ValueError):
                pass
        rows.append({'id': k, 'agent': meta.get('label') or meta.get('agent'), 'busy': bool(open_ids),
                     'devices': clients, 'cwd': meta.get('cwd', ''), 'title': title,
                     'self': k == os.environ.get('OMNIMEA_ACP_SELF')})
    if a.json:
        print(json.dumps(rows, ensure_ascii=False, indent=1))
        return
    for r in rows:
        print('%s  %-16s %-5s %d dev  %s%s%s' % (r['id'][:8], r['agent'], 'busy' if r['busy'] else 'idle', r['devices'],
                                                 r['cwd'], '  · ' + r['title'] if r['title'] else '', '  (self)' if r['self'] else ''))


def show(msgs, tools):
    for m in msgs:
        if m['role'] == 'tool':
            if tools:
                print('  · ' + m['text'])
            continue
        who = 'user' if m['role'] == 'user' else 'agent'
        if m.get('by'):
            who += ' (' + m['by'] + ')'
        print('## ' + who)
        print(m['text'].strip())
        print()


def cmd_read(a):
    _, d, _ = find(a.id)
    msgs, open_ids, _, _ = scan(d)
    if not a.tools:
        msgs = [m for m in msgs if m['role'] != 'tool']
    msgs = msgs[-a.last:] if a.last > 0 else msgs
    if a.json:
        print(json.dumps({'busy': bool(open_ids), 'messages': msgs}, ensure_ascii=False, indent=1))
    else:
        show(msgs, a.tools)
        if open_ids:
            print('(the agent is at work)')


def wait_idle(d, timeout):
    end = time.time() + timeout
    while scan(d)[1]:
        if time.time() > end:
            die('the agent is still at work', 2)
        if not alive(d):
            die('the agent ended', 3)
        time.sleep(1)


class Lock:
    """The relays' lock on the pipe (`flock` on `lock`, else a `w` folder): one whole line at a time."""

    def __init__(self, d):
        self.d, self.f = d, None

    def __enter__(self):
        if shutil.which('flock'):
            import fcntl
            self.f = open(os.path.join(self.d, 'lock'), 'a')
            fcntl.flock(self.f, fcntl.LOCK_EX)
        else:
            for _ in range(50):
                try:
                    os.mkdir(os.path.join(self.d, 'w'))
                    break
                except FileExistsError:
                    time.sleep(0.1)
        return self

    def __exit__(self, *_):
        if self.f:
            self.f.close()
        else:
            try:
                os.rmdir(os.path.join(self.d, 'w'))
            except OSError:
                pass


def cmd_send(a):
    k, d, meta = find(a.id)
    text = ' '.join(a.text).strip()
    if text == '-':
        text = sys.stdin.read().strip()
    if not text:
        die('nothing to send')
    if k == os.environ.get('OMNIMEA_ACP_SELF') and a.wait:
        die('an agent cannot wait for its own answer')
    if not a.now:
        wait_idle(d, a.timeout)
    rid = CLI_ID_BASE + random.getrandbits(40)
    line = json.dumps({'jsonrpc': '2.0', 'id': rid, 'method': 'session/prompt',
                       'params': {'sessionId': meta['session_id'], 'prompt': [{'type': 'text', 'text': text}]}},
                      ensure_ascii=False, separators=(',', ':'))
    name = ''.join(c for c in (a.sender or os.environ.get('OMNIMEA_ACP_NAME') or 'cli') if c.isalnum() or c in '-_.')[:40]
    start = os.path.getsize(os.path.join(d, 'out'))
    with Lock(d):
        with open(os.path.join(d, 'out'), 'a', encoding='utf-8') as out:
            out.write('{"by":%s,"said":%s}\n' % (json.dumps('cli:' + name), line))
        try:
            fd = os.open(os.path.join(d, 'in'), os.O_WRONLY | os.O_NONBLOCK)
        except OSError:
            die('the agent does not read its input', 3)
        os.set_blocking(fd, True)
        os.write(fd, (line + '\n').encode('utf-8'))
        os.close(fd)
    if not a.wait:
        print('sent')
        return
    end = time.time() + a.timeout
    pos, answer, asked = start, [], False
    while True:
        for pos, v in lines(d, pos):
            if v.get('id') == rid and 'method' not in v:
                print(''.join(answer).strip())
                if 'error' in v:
                    die('the agent answered with an error: ' + json.dumps(v['error'])[:300], 4)
                return
            if v.get('method') == 'session/request_permission' and not asked:
                asked = True
                print('(the agent asks a permission: answer it in Omnimea)', file=sys.stderr)
            u = (v.get('params') or {}).get('update') or {}
            if u.get('sessionUpdate') == 'agent_message_chunk':
                answer.append(text_of(u))
        if time.time() > end:
            print(''.join(answer).strip())
            die('no end of the turn yet', 2)
        if not alive(d):
            die('the agent ended', 3)
        time.sleep(0.5)


def main():
    p = argparse.ArgumentParser(prog='omnimea-acp', description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest='cmd', required=True)
    s = sub.add_parser('list')
    s.add_argument('--json', action='store_true')
    s = sub.add_parser('read')
    s.add_argument('id')
    s.add_argument('--last', type=int, default=20)
    s.add_argument('--tools', action='store_true')
    s.add_argument('--json', action='store_true')
    s = sub.add_parser('send')
    s.add_argument('id')
    s.add_argument('text', nargs='+')
    s.add_argument('--wait', action='store_true')
    s.add_argument('--now', action='store_true')
    s.add_argument('--from', dest='sender')
    s.add_argument('--timeout', type=int, default=1800)
    s = sub.add_parser('wait')
    s.add_argument('id')
    s.add_argument('--timeout', type=int, default=1800)
    a = p.parse_args()
    if a.cmd == 'list':
        cmd_list(a)
    elif a.cmd == 'read':
        cmd_read(a)
    elif a.cmd == 'send':
        cmd_send(a)
    else:
        wait_idle(find(a.id)[1], a.timeout)
        print('idle')


if __name__ == '__main__':
    main()
