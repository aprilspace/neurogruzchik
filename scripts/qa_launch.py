"""Launch an isolated QA conversation on the local Agent Server.

Creates a dedicated git worktree at the requested commit and starts an
independent OpenHands conversation inside it. Reads the local session key
from OPENHANDS_AUTOMATION_API_KEY; never stores or prints secrets.
"""

import argparse
import json
import os
import sys
import urllib.request

DEFAULT_BASE = 'http://localhost:18000'
DEFAULT_REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), '..'))


def request(base, key, path, payload=None, extra=None):
    headers = {'X-Session-API-Key': key, 'Content-Type': 'application/json'}
    if extra:
        headers.update(extra)
    data = json.dumps(payload).encode('utf-8') if payload is not None else None
    req = urllib.request.Request(base.rstrip('/') + path, data=data, headers=headers)
    with urllib.request.urlopen(req, timeout=60) as resp:
        return resp.status, json.load(resp)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--sha', required=True, help='exact commit SHA QA must verify')
    ap.add_argument('--title', required=True)
    ap.add_argument('--prompt-file', required=True, help='UTF-8 QA task prompt')
    ap.add_argument('--repo', default=DEFAULT_REPO)
    ap.add_argument('--base-url', default=os.environ.get('OPENHANDS_API_URL', DEFAULT_BASE))
    ap.add_argument('--max-iterations', type=int, default=500)
    args = ap.parse_args()

    key = os.environ.get('OPENHANDS_AUTOMATION_API_KEY')
    if not key:
        sys.exit('OPENHANDS_AUTOMATION_API_KEY is not set')
    if not os.path.exists(os.path.join(args.repo, '.git')):
        sys.exit('repository not found: ' + args.repo)

    with open(args.prompt_file, encoding='utf-8') as f:
        prompt = f.read().strip()
    if not prompt:
        sys.exit('empty prompt')

    _, settings = request(args.base_url, key, '/api/settings', extra={'X-Expose-Secrets': 'encrypted'})
    agent = settings['agent_settings']
    agent.pop('schema_version', None)
    agent.pop('mcp_config', None)
    agent['tools'] = [
        {'name': 'terminal', 'params': {}},
        {'name': 'file_editor', 'params': {}},
        {'name': 'task_tracker', 'params': {}},
    ]
    ctx = agent.get('agent_context') or {}
    ctx.update({'load_public_skills': True, 'load_user_skills': True, 'load_project_skills': True})
    agent['agent_context'] = ctx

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
    status, conv = request(args.base_url, key, '/api/conversations', payload)
    print(json.dumps({
        'status': status,
        'id': conv.get('id'),
        'workspace': conv.get('workspace'),
        'execution_status': conv.get('execution_status'),
        'url': 'http://localhost:8000/conversations/' + str(conv.get('id')),
    }, ensure_ascii=False))


if __name__ == '__main__':
    main()
