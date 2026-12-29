// Made-up data for the design mock-ups; replaced by the core (sb-core over Tauri IPC) later.

export type Os = 'ubuntu' | 'debian' | 'alpine' | 'centos' | 'freebsd' | 'mikrotik' | 'windows' | 'macos'

export interface Host {
  id: string
  name: string
  user: string
  address: string
  port?: number
  os: Os
  color: number
  tags: string[]
  prod?: boolean
  jump?: string
  online: 'ok' | 'down' | 'unknown'
  lastSeen: string
  tunnels?: number
}

export interface Group {
  name: string
  hosts: Host[]
}

const h = (id: string, rest: Omit<Host, 'id'>): Host => ({ id, ...rest })

export const groups: Group[] = [
  {
    name: 'Дом',
    hosts: [
      h('nas', { name: 'nas', user: 'admin', address: '192.0.2.10', os: 'debian', color: 2, tags: ['backup', 'smb'], online: 'ok', lastSeen: '5m', tunnels: 1 }),
      h('router', { name: 'router', user: 'admin', address: '192.0.2.1', os: 'mikrotik', color: 7, tags: ['net'], online: 'ok', lastSeen: '2d' }),
      h('pi', { name: 'pihole', user: 'pi', address: '192.0.2.53', os: 'debian', color: 1, tags: ['dns'], online: 'ok', lastSeen: '1w' }),
      h('mac', { name: 'studio', user: 'alex', address: 'studio.local', os: 'macos', color: 3, tags: [], online: 'down', lastSeen: '3w' }),
    ],
  },
  {
    name: 'Продакшен',
    hosts: [
      h('web1', { name: 'web-1', user: 'deploy', address: '203.0.113.21', os: 'ubuntu', color: 0, tags: ['nginx', 'php'], prod: true, jump: 'bastion', online: 'ok', lastSeen: '12m', tunnels: 2 }),
      h('web2', { name: 'web-2', user: 'deploy', address: '203.0.113.22', os: 'ubuntu', color: 0, tags: ['nginx'], prod: true, jump: 'bastion', online: 'ok', lastSeen: '1h' }),
      h('db', { name: 'db-main', user: 'postgres', address: '198.51.100.12', os: 'debian', color: 4, tags: ['postgres'], prod: true, jump: 'bastion', online: 'ok', lastSeen: '3h', tunnels: 1 }),
      h('bastion', { name: 'bastion', user: 'ops', address: 'bastion.example.org', port: 2222, os: 'alpine', color: 5, tags: ['jump'], online: 'ok', lastSeen: '12m' }),
    ],
  },
  {
    name: '~/.ssh/config',
    hosts: [
      h('vps', { name: 'vps-paris', user: 'root', address: '198.51.100.7', port: 2222, os: 'debian', color: 6, tags: ['web'], online: 'unknown', lastSeen: '—' }),
      h('build', { name: 'build-box', user: 'ci', address: 'build.internal', os: 'centos', color: 3, tags: ['ci'], online: 'ok', lastSeen: '6h' }),
      h('win', { name: 'win-jump', user: 'Administrator', address: '198.51.100.94', os: 'windows', color: 2, tags: [], online: 'down', lastSeen: '2mo' }),
    ],
  },
]

export const allHosts = groups.flatMap((g) => g.hosts)

export const tunnels = [
  { name: 'Postgres prod', type: 'L', from: '127.0.0.1:5433', to: 'localhost:5432', via: 'db-main', on: true, sent: '18.2 MB', received: '231 MB', conns: 3 },
  { name: 'Grafana', type: 'L', from: '127.0.0.1:3000', to: '198.51.100.40:3000', via: 'web-1', on: true, sent: '1.1 MB', received: '14.6 MB', conns: 1 },
  { name: 'Browser via VPS', type: 'D', from: '127.0.0.1:1080', to: 'SOCKS5', via: 'vps-paris', on: false, sent: '0 B', received: '0 B', conns: 0 },
  { name: 'Home Assistant → VPS', type: 'R', from: 'server:8123', to: '192.0.2.30:8123', via: 'nas', on: true, sent: '3.4 MB', received: '920 KB', conns: 0 },
]

export const keys = [
  { name: 'laptop-2026', type: 'ED25519', fingerprint: 'SHA256:8rgxhZHhqLpX7tDm1LsjpdlayPFUz3cWSJwaJ/HqHus', hosts: 9, local: false, passphrase: false },
  { name: 'deploy-ci', type: 'ED25519', fingerprint: 'SHA256:Q2v1o8m9GqJw3s5Yb6LkPZ0r7uT4xN1cE8dA2fH6iKo', hosts: 3, local: false, passphrase: true },
  { name: 'old-rsa', type: 'RSA 3072', fingerprint: 'SHA256:pX9k2LmN4qR7tV1wZ3bC5dF8gH0jK6lM2nP4rS7uVxY', hosts: 1, local: false, passphrase: true },
  { name: 'yubikey-touch', type: 'ECDSA P-256', fingerprint: 'SHA256:aB3cD5eF7gH9iJ1kL3mN5oP7qR9sT1uV3wX5yZ7aB9c', hosts: 4, local: true, passphrase: false },
]

export const devices = [
  { name: 'MacBook Air', platform: 'macOS', seen: '0m', me: true },
  { name: 'Work PC', platform: 'Windows', seen: '2h', me: false },
  { name: 'dev-server (CLI)', platform: 'Linux', seen: '1d', me: false },
]

export const remoteFiles = [
  { name: '..', dir: true, size: '', mode: '', mtime: '' },
  { name: 'conf.d', dir: true, size: '', mode: 'drwxr-xr-x', mtime: '2026-11-12' },
  { name: 'sites-available', dir: true, size: '', mode: 'drwxr-xr-x', mtime: '2026-11-28' },
  { name: 'sites-enabled', dir: true, size: '', mode: 'drwxr-xr-x', mtime: '2026-11-28' },
  { name: 'snippets', dir: true, size: '', mode: 'drwxr-xr-x', mtime: '2026-10-03' },
  { name: 'fastcgi_params', dir: false, size: '1.0 KB', mode: '-rw-r--r--', mtime: '2026-10-03' },
  { name: 'mime.types', dir: false, size: '5.3 KB', mode: '-rw-r--r--', mtime: '2026-10-03' },
  { name: 'nginx.conf', dir: false, size: '1.4 KB', mode: '-rw-r--r--', mtime: '2026-11-29' },
]

export const localFiles = [
  { name: '..', dir: true, size: '', mode: '', mtime: '' },
  { name: 'backups', dir: true, size: '', mode: 'drwxr-xr-x', mtime: '2026-11-28' },
  { name: 'certs', dir: true, size: '', mode: 'drwx------', mtime: '2026-11-01' },
  { name: 'nginx.conf.bak', dir: false, size: '1.4 KB', mode: '-rw-r--r--', mtime: '2026-11-29' },
  { name: 'dump-2026-11-28.sql.gz', dir: false, size: '412 MB', mode: '-rw-------', mtime: '2026-11-28' },
]

export const nginxConf = `user www-data;
worker_processes auto;
pid /run/nginx.pid;

events {
    worker_connections 768;
}

http {
    sendfile on;
    tcp_nopush on;
    types_hash_max_size 2048;
    server_tokens off;

    include /etc/nginx/mime.types;
    default_type application/octet-stream;

    ssl_protocols TLSv1.2 TLSv1.3;
    ssl_prefer_server_ciphers on;

    access_log /var/log/nginx/access.log;
    error_log /var/log/nginx/error.log;

    gzip on;
    gzip_types text/plain text/css application/json application/javascript;

    include /etc/nginx/conf.d/app.conf;
    include /etc/nginx/sites-enabled/default;
}
`

export const recoveryWords =
  'canyon orbit velvet hammer glide pepper lunar civil seminar harbor quote antique fossil method ribbon drift echo saddle venture timber noble wisdom ankle ozone'.split(
    ' ',
  )
