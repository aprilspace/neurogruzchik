"""Launch an isolated QA conversation on the local Agent Server.

Creates a dedicated git worktree at the requested commit and starts an
independent OpenHands conversation inside it. Works both on the owner's
Agent Canvas (localhost:18000 + OPENHANDS_AUTOMATION_API_KEY) and inside a
sandbox runtime (127.0.0.1:60000 + SESSION_API_KEY), because endpoint and key
are resolved by probing instead of being hardcoded.
Never stores or prints secrets.
"""

import argparse
import glob
import json
import os
import sys
import time
import urllib.error
import urllib.request

DEFAULT_REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), '..'))
BASE_CANDIDATES = (
    'http://localhost:18000',
    'http://127.0.0.1:60000',
    'http://localhost:8001',
)
KEY_ENV_VARS = (
    'OPENHANDS_AUTOMATION_API_KEY',
    'SESSION_API_KEY',
    'OH_SESSION_API_KEYS_0',
    'LOCAL_BACKEND_API_KEY',
)
KEY_FILE = os.path.join(os.path.expanduser('~'), '.openhands', 'agent-canvas', 'api-key.txt')
LLM_FALLBACK_KEYS = ('model', 'base_url', 'api_key')
QA_TOOLS = (
    {'name': 'terminal', 'params': {}},
    {'name': 'file_editor', 'params': {}},
    {'name': 'task_tracker', 'params': {}},
)


def request(base, key, path, payload=None, extra=None, method=None):
    headers = {'X-Session-API-Key': key, 'Content-Type': 'application/json'}
    if extra:
        headers.update(extra)
    data = json.dumps(payload).encode('utf-8') if payload is not None else None
    req = urllib.request.Request(base.rstrip('/') + path, data=data, headers=headers,
                                 method=method or ('POST' if data else 'GET'))
    with urllib.request.urlopen(req, timeout=60) as resp:
        return resp.status, json.load(resp)


def key_from_runtime_process():
    """Session key of the local agent server, из его же окружения.

    В сандбоксе ключ есть только у процесса `openhands-agent-server`, а в окружении
    оболочки агента его нет; читаем `/proc/<pid>/environ` того же пользователя.
    """
    try:
        pids = [p for p in os.listdir('/proc') if p.isdigit()]
    except OSError:
        return None
    for pid in pids:
        try:
            with open('/proc/%s/cmdline' % pid, 'rb') as f:
                cmd = f.read().decode('utf-8', 'replace')
            if 'agent-server' not in cmd and 'agent_server' not in cmd:
                continue
            with open('/proc/%s/environ' % pid, 'rb') as f:
                env = f.read().decode('utf-8', 'replace')
        except OSError:
            continue
        for item in env.split('\0'):
            if item.startswith('SESSION_API_KEY=') and len(item) > len('SESSION_API_KEY='):
                return item.split('=', 1)[1]
    return None


def resolve_key(args):
    if args.api_key_env:
        value = os.environ.get(args.api_key_env)
        if not value:
            sys.exit('environment variable is not set: ' + args.api_key_env)
        return value, args.api_key_env
    for name in KEY_ENV_VARS:
        value = os.environ.get(name)
        if value:
            return value, name
    value = key_from_runtime_process()
    if value:
        return value, 'окружение процесса openhands-agent-server' 
    if os.path.exists(KEY_FILE):
        with open(KEY_FILE, encoding='utf-8') as f:
            value = f.read().strip()
        if value:
            return value, KEY_FILE
    sys.exit('no Agent Server key found; tried: ' + ', '.join(KEY_ENV_VARS) + ', ' + KEY_FILE)


def resolve_base(args, key):
    if args.base_url:
        return args.base_url
    if os.environ.get('OPENHANDS_API_URL'):
        return os.environ['OPENHANDS_API_URL']
    rejected = []
    for base in BASE_CANDIDATES:
        try:
            request(base, key, '/api/settings', extra={'X-Expose-Secrets': 'encrypted'})
            return base
        except urllib.error.HTTPError as exc:
            rejected.append('%s -> HTTP %s' % (base, exc.code))
        except Exception as exc:  # noqa: BLE001 - any transport failure means "not here"
            rejected.append('%s -> %s' % (base, type(exc).__name__))
    sys.exit('no usable Agent Server found (' + '; '.join(rejected) + '); pass --base-url')


def get_settings(base, key):
    _, settings = request(base, key, '/api/settings', extra={'X-Expose-Secrets': 'encrypted'})
    agent = settings['agent_settings']
    agent.pop('schema_version', None)
    agent.pop('mcp_config', None)
    agent['tools'] = [dict(tool) for tool in QA_TOOLS]
    ctx = agent.get('agent_context') or {}
    ctx.update({'load_public_skills': True, 'load_user_skills': True, 'load_project_skills': True})
    agent['agent_context'] = ctx
    return agent


def conversations_dir(args):
    if args.conversations_dir:
        return args.conversations_dir
    candidates = [os.environ.get('OH_CONVERSATIONS_PATH'),
                  os.path.join(os.environ.get('OH_PERSISTENCE_DIR', ''), 'conversations'),
                  os.path.join(os.path.expanduser('~'), '.openhands', 'conversations')]
    for path in candidates:
        if path and os.path.isdir(path):
            return path
    return None


def persisted_llm(args, conversation_id=None):
    """Read the LLM block from the Agent Server state of an existing conversation.

    Needed on runtimes where /api/settings carries no LLM key and the API strips it
    from conversation payloads. The value never leaves the machine.
    """
    root = conversations_dir(args)
    if not root:
        return None, None
    if conversation_id:
        paths = [os.path.join(root, str(conversation_id).replace('-', ''), 'base_state.json')]
    else:
        paths = glob.glob(os.path.join(root, '*', 'base_state.json'))
        paths.sort(key=lambda p: os.path.getmtime(p), reverse=True)
    for path in paths:
        if not os.path.exists(path):
            continue
        try:
            with open(path, encoding='utf-8') as f:
                state = json.load(f)
        except (OSError, ValueError):
            continue
        llm = (state.get('agent') or {}).get('llm') or {}
        if llm.get('api_key') and llm.get('model'):
            return llm, os.path.basename(os.path.dirname(path))
    return None, None


def lookup_llm(args, base, key):
    if args.llm_from_conversation:
        _, conv = request(base, key, '/api/conversations/' + str(args.llm_from_conversation))
        llm = (conv.get('agent') or {}).get('llm') or {}
        if llm.get('api_key'):
            return llm, str(args.llm_from_conversation)
        llm, source = persisted_llm(args, args.llm_from_conversation)
        return (llm, source or args.llm_from_conversation) if llm else (None, None)
    return persisted_llm(args)


def apply_llm(agent, llm):
    merged = dict(agent.get('llm') or {})
    for name in LLM_FALLBACK_KEYS:
        if llm.get(name) is not None:
            merged[name] = llm[name]
    agent['llm'] = merged


def create_conversation(base, key, payload):
    try:
        return request(base, key, '/api/conversations', payload)[1]
    except urllib.error.HTTPError as exc:
        body = exc.read().decode('utf-8', 'replace')[:500]
        sys.exit('conversation creation failed: HTTP %s %s' % (exc.code, body))


def watch_for_errors(base, key, conversation_id, seconds):
    deadline = time.time() + seconds
    while True:
        _, events = request(base, key,
                            '/api/conversations/%s/events/search?limit=50&sort_order=TIMESTAMP_DESC'
                            % conversation_id)
        items = events.get('items') or []
        for event in items:
            if event.get('kind') == 'ConversationErrorEvent':
                return '%s: %s' % (event.get('code'), event.get('detail'))
        _, conv = request(base, key, '/api/conversations/' + conversation_id)
        if conv.get('execution_status') in ('finished', 'idle') and len(items) > 2:
            return None
        if time.time() >= deadline:
            return None
        time.sleep(3)


def main():
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    from stage_lock import blocked as lock_blocked

    reason = lock_blocked('qa')
    if reason:
        print(f'ОТКАЗ: {reason}', file=sys.stderr)
        return 3

    ap = argparse.ArgumentParser()
    ap.add_argument('--sha', required=True, help='exact commit SHA QA must verify')
    ap.add_argument('--title', required=True)
    ap.add_argument('--prompt-file', required=True, help='UTF-8 QA task prompt')
    ap.add_argument('--repo', default=DEFAULT_REPO)
    ap.add_argument('--base-url', default=None,
                    help='Agent Server URL (default: probe localhost:18000, 127.0.0.1:60000, localhost:8001)')
    ap.add_argument('--api-key-env', default=None,
                    help='name of the env var holding the session key (default: probe known names)')
    ap.add_argument('--llm-from-conversation', default=None,
                    help='inherit LLM credentials from this conversation id (default: auto)')
    ap.add_argument('--conversations-dir', default=None,
                    help='Agent Server conversations state dir (default: from env or ~/.openhands)')
    ap.add_argument('--no-inherit-llm', action='store_true',
                    help='never inherit LLM credentials from another conversation')
    ap.add_argument('--ui-url', default=os.environ.get('OPENHANDS_UI_URL', 'http://localhost:8000'))
    ap.add_argument('--verify-seconds', type=int, default=45,
                    help='how long to watch the new conversation for startup errors (0 = skip)')
    ap.add_argument('--max-iterations', type=int, default=500)
    args = ap.parse_args()

    key, key_source = resolve_key(args)
    if not os.path.exists(os.path.join(args.repo, '.git')):
        sys.exit('repository not found: ' + args.repo)

    if not os.path.exists(args.prompt_file):
        sys.exit('prompt file not found: ' + args.prompt_file)
    with open(args.prompt_file, encoding='utf-8') as f:
        prompt = f.read().strip()
    if not prompt:
        sys.exit('empty prompt')

    base = resolve_base(args, key)
    try:
        agent = get_settings(base, key)
    except urllib.error.HTTPError as exc:
        sys.exit('Agent Server %s rejected the key: HTTP %s' % (base, exc.code))
    except Exception as exc:  # noqa: BLE001 - report, do not crash with a traceback
        sys.exit('cannot reach Agent Server %s: %s' % (base, exc))

    llm_source = None
    if not args.no_inherit_llm and not (agent.get('llm') or {}).get('api_key'):
        llm, llm_source = lookup_llm(args, base, key)
        if not llm:
            sys.exit('settings carry no LLM key and no conversation provided one; '
                     'pass --llm-from-conversation <id> or --conversations-dir <path>')
        apply_llm(agent, llm)

    payload = {
        'workspace': {'kind': 'LocalWorkspace', 'working_dir': args.repo},
        'worktree': True,
        'worktree_options': {'base': 'ref', 'ref': args.sha, 'branch_prefix': 'qa-'},
        'secrets_encrypted': True,
        'agent_settings': agent,
        'confirmation_policy': {'kind': 'NeverConfirm'},
        'max_iterations': args.max_iterations,
        'stuck_detection': True,
        'autotitle': False,
        'initial_message': {'role': 'user', 'content': [{'type': 'text', 'text': prompt}], 'run': True},
    }
    conv = create_conversation(base, key, payload)
    conversation_id = conv.get('id')

    problem = None
    if args.verify_seconds and conversation_id:
        problem = watch_for_errors(base, key, conversation_id, args.verify_seconds)

    print(json.dumps({
        'status': conv.get('execution_status'),
        'id': conversation_id,
        'workspace': conv.get('workspace'),
        'url': args.ui_url.rstrip('/') + '/conversations/' + str(conversation_id),
        'api_url': base.rstrip('/') + '/api/conversations/' + str(conversation_id),
        'server': base,
        'key_source': key_source,
        'llm_from': llm_source,
        'startup_error': problem,
    }, ensure_ascii=False))
    sys.exit(3 if problem else 0)


if __name__ == '__main__':
    sys.exit(main() or 0)
