project(
  'alien-isolation',
  version: '0.1',
  meson_version: '>=1.2',
)

python = find_program('python3')

domain_input = files('src/domains/domain-list.toml')
configure_file(
  input: domain_input,
  output: 'domain-manifest.txt',
  command: [
    python,
    files('build-system/domains.py'),
    '--root',
    meson.project_source_root(),
    '@INPUT@',
    '@OUTPUT@',
  ],
)

domain_manifest = run_command(
  python,
  files('build-system/domains.py'),
  '--root',
  meson.project_source_root(),
  domain_input,
  check: true,
).stdout().strip()

if domain_manifest == ''
  error('domain-list.toml resolved no domains')
endif

domain_entries = []
foreach line : domain_manifest.split('\n')
  fields = line.split(' ')
  if fields.length() != 3
    error('invalid domain manifest line: ' + line)
  endif
  domain_entries += {
    'group': fields[0],
    'name': fields[1],
    'manifest': fields[2],
  }
endforeach

message('resolved @0@ domain manifests'.format(domain_entries.length()))
