project(
  'alien-isolation',
  version: '0.1',
  meson_version: '>=1.2',
)

python = find_program('python3')
package_script = files('build-system/package.py')
cargo_script = files('build-system/cargo_adapter.py')
fs = import('fs')

source_root = meson.project_source_root()
build_root = meson.project_build_root()
src_root = join_paths(source_root, 'src')
domains_root = join_paths(src_root, 'domains')
domain_log = get_option('domain_log_level')
cargo_lock = join_paths(build_root, 'cargo-adapter.lock')
cargo_trace = join_paths(build_root, 'cargo-trace.jsonl')

domain_input = files('src/domains/domain-list.toml')
configure_file(
  input: domain_input,
  output: 'domain-manifest.txt',
  command: [
    python,
    files('build-system/domains.py'),
    '--root',
    source_root,
    '@INPUT@',
    '@OUTPUT@',
  ],
)

domain_manifest = run_command(
  python,
  files('build-system/domains.py'),
  '--root',
  source_root,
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

# ---------------------------------------------------------------------------
# QEMU options and shared inputs
# ---------------------------------------------------------------------------

qemu_harts = [1, 2, 4, 8]
foreach raw : get_option('extra_qemu_harts')
  value = raw.to_int()
  if value <= 0
    error('extra_qemu_harts entries must be positive')
  endif
  if not (value in qemu_harts)
    qemu_harts += value
  endif
endforeach

qemu_hart_arg = ''
foreach hart : qemu_harts
  if qemu_hart_arg != ''
    qemu_hart_arg += ','
  endif
  qemu_hart_arg += hart.to_string()
endforeach

models_dir = join_paths(src_root, 'user', 'capps', 'models')
stories_model = join_paths(models_dir, 'stories260K.bin')
tokenizer_model = join_paths(models_dir, 'tok512.bin')
have_models = fs.exists(stories_model) and fs.exists(tokenizer_model)
manifest_args = [
  python,
  files('build-system/manifest.py'),
  '--output',
  '@OUTPUT@',
  '--qemu-harts',
  qemu_hart_arg,
]
if have_models and 2 in qemu_harts
  manifest_args += ['--have-models']
endif
configure_file(
  input: files('build-system/manifest.py'),
  output: 'image-manifest.json',
  command: manifest_args,
)

musl_cc = find_program('riscv64-linux-musl-gcc')
libgcc = run_command(musl_cc, '-print-libgcc-file-name', check: true).stdout().strip()
musl_cc_path = musl_cc.full_path()

bash_source = join_paths(src_root, 'user', 'bin', 'bash')
user_linker = join_paths(src_root, 'user', 'apps', 'linker.ld')
domain_linker = join_paths(domains_root, 'domain.ld')
domain_target_json = join_paths(domains_root, 'riscv64.json')

# ---------------------------------------------------------------------------
# Cargo target specifications
# ---------------------------------------------------------------------------

cargo_specs = []
domain_cargo_args = [
  'build',
  '--locked',
  '--release',
  '--target',
  './riscv64.json',
  '-Zbuild-std=core,alloc',
  '-Zbuild-std-features=compiler-builtins-mem',
]
domain_env = [
  'PLATFORM=qemu_riscv',
  'LOG=' + domain_log,
  'CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback',
]
domain_inputs = [domain_linker, domain_target_json]

trace_domain_found = false
crash_domain_found = false
foreach entry : domain_entries
  name = entry['name']
  manifest = entry['manifest']
  normal_output = 'qemu_domain_normal_g' + name
  cargo_specs += [{
    'name': normal_output,
    'workdir': domains_root,
    'target_dir': join_paths(build_root, 'cargo', 'qemu-domain-normal-' + domain_log.to_lower()),
    'outputs': [normal_output],
    'artifacts': ['g' + name],
    'cargo_args': domain_cargo_args + ['--manifest-path', './' + manifest],
    'env': domain_env,
    'inputs': domain_inputs,
  }]
  if name == 'vfs'
    trace_domain_found = true
    cargo_specs += [{
      'name': 'qemu_domain_trace_gvfs',
      'workdir': domains_root,
      'target_dir': join_paths(build_root, 'cargo', 'qemu-domain-trace-' + domain_log.to_lower()),
      'outputs': ['qemu_domain_trace_gvfs'],
      'artifacts': ['gvfs'],
      'cargo_args': domain_cargo_args + [
        '--manifest-path',
        './' + manifest,
        '--features',
        'vfs/page-cache-trace',
      ],
      'env': domain_env,
      'inputs': domain_inputs,
    }]
  endif
  if name == 'virtio_mmio_block'
    crash_domain_found = true
    cargo_specs += [{
      'name': 'qemu_domain_crash_gvirtio_mmio_block',
      'workdir': domains_root,
      'target_dir': join_paths(build_root, 'cargo', 'qemu-domain-crash-' + domain_log.to_lower()),
      'outputs': ['qemu_domain_crash_gvirtio_mmio_block'],
      'artifacts': ['gvirtio_mmio_block'],
      'cargo_args': domain_cargo_args + [
        '--manifest-path',
        './' + manifest,
        '--features',
        'crash',
      ],
      'env': domain_env,
      'inputs': domain_inputs,
    }]
  endif
endforeach

if not trace_domain_found
  error('page-cache trace requires the vfs domain')
endif
if not crash_domain_found
  error('block crash image requires the virtio_mmio_block domain')
endif

kernel_cargo_args = [
  'build',
  '--locked',
  '--release',
  '-p',
  'kernel',
  '--target',
  './tools/riscv64.json',
  '-Zbuild-std=core,alloc',
  '-Zbuild-std-features=compiler-builtins-mem',
]
kernel_inputs = [
  join_paths(src_root, 'tools', 'link.ld'),
  join_paths(src_root, 'tools', 'riscv64.json'),
]
foreach hart : qemu_harts
  hart_text = hart.to_string()
  kernel_output = 'qemu_kernel_smp_' + hart_text
  cargo_specs += [{
    'name': kernel_output,
    'workdir': src_root,
    'target_dir': join_paths(build_root, 'cargo', 'qemu-kernel-smp-' + hart_text),
    'outputs': [kernel_output],
    'artifacts': ['kernel'],
    'cargo_args': kernel_cargo_args,
    'env': [
      'PLATFORM=qemu_riscv',
      'SMP=' + hart_text,
      'RUSTFLAGS=--cfg getrandom_backend="custom"',
    ],
    'inputs': kernel_inputs,
  }]
endforeach

cargo_specs += [{
  'name': 'qemu_guest_rust',
  'workdir': src_root,
  'target_dir': join_paths(build_root, 'cargo', 'qemu-guest-rust'),
  'outputs': [
    'qemu_guest_init',
    'qemu_guest_dvfs',
    'qemu_guest_dlog',
    'qemu_guest_dtest',
    'qemu_guest_dtask',
    'qemu_guest_dnet',
  ],
  'artifacts': ['init', 'dvfs', 'dlog', 'dtest', 'dtask', 'dnet'],
  'cargo_args': [
    'build',
    '--locked',
    '--release',
    '--target',
    'riscv64gc-unknown-none-elf',
    '-p',
    'init',
    '-p',
    'dvfs',
    '-p',
    'dlog',
    '-p',
    'dtest',
    '-p',
    'dtask',
    '-p',
    'dnet',
  ],
  'env': ['RUSTFLAGS=-C link-arg=-T' + user_linker],
  'inputs': [user_linker, musl_cc_path],
}]

cargo_specs += [{
  'name': 'qemu_guest_ftest',
  'workdir': src_root,
  'target_dir': join_paths(build_root, 'cargo', 'qemu-guest-musl'),
  'outputs': ['qemu_guest_fat_identity', 'qemu_guest_page_cache'],
  'artifacts': ['fat-identity', 'page-cache'],
  'cargo_args': [
    'build',
    '--locked',
    '--release',
    '--target',
    'riscv64gc-unknown-linux-musl',
    '-p',
    'ftest',
    '--bin',
    'fat-identity',
    '--bin',
    'page-cache',
  ],
  'env': [
    'RUSTFLAGS=-C link-self-contained=yes -C target-feature=+crt-static -C link-arg='
    + libgcc,
  ],
  'inputs': [musl_cc_path],
}]

cargo_targets = {}
foreach spec : cargo_specs
  command = [
    python,
    cargo_script,
    '--workdir',
    spec['workdir'],
    '--target-dir',
    spec['target_dir'],
    '--lock-file',
    cargo_lock,
    '--trace-log',
    cargo_trace,
  ]
  foreach index : range(spec['outputs'].length())
    command += [
      '--export',
      spec['artifacts'][index] + '=' + join_paths(build_root, spec['outputs'][index]),
    ]
  endforeach
  foreach item : spec['env']
    command += ['--env', item]
  endforeach
  foreach item : spec['inputs']
    command += ['--input-file', item]
  endforeach
  foreach item : spec['cargo_args']
    command += ['--cargo-arg=' + item]
  endforeach
  cargo_targets += {
    spec['name']: custom_target(
      spec['name'],
      output: spec['outputs'],
      command: command,
      build_always_stale: true,
      build_by_default: false,
    ),
  }
endforeach

# ---------------------------------------------------------------------------
# QEMU C guest binaries
# ---------------------------------------------------------------------------

base_c_flags = [
  '--flag=-static',
  '--flag=-O2',
  '--flag=-Wall',
  '--flag=-Wextra',
  '--flag=-fno-strict-aliasing',
]
hello_c_flags = base_c_flags + ['--lib=-lm']
llama2_c_flags = base_c_flags + [
  '--flag=-std=gnu11',
  '--flag=-include',
  '--flag=stdint.h',
  '--flag=-Wno-implicit-function-declaration',
  '--lib=-lm',
]
capp_specs = [
  {
    'name': 'qemu_capp_hello',
    'input': files('src/user/capps/hello.c'),
    'flags': hello_c_flags,
  },
  {
    'name': 'qemu_capp_llama2',
    'input': files('src/user/capps/llama2/run.c'),
    'flags': llama2_c_flags,
  },
]
capp_targets = {}
foreach spec : capp_specs
  capp_command = [
    python,
    package_script,
    'cc',
    '--compiler',
    musl_cc,
    '--source',
    '@INPUT@',
    '--output',
    '@OUTPUT@',
  ] + spec['flags']
  capp_targets += {
    spec['name']: custom_target(
      spec['name'],
      input: spec['input'],
      output: spec['name'],
      command: capp_command,
      build_by_default: false,
    ),
  }
endforeach

# ---------------------------------------------------------------------------
# QEMU initramfs variants
# ---------------------------------------------------------------------------

normal_init_files = [bash_source + '::bin/bash']
normal_init_depends = []
trace_init_files = [bash_source + '::bin/bash']
trace_init_depends = []
crash_init_files = [bash_source + '::bin/bash']
crash_init_depends = []
foreach entry : domain_entries
  if entry['group'] != 'init'
    continue
  endif
  name = entry['name']
  normal_source = join_paths(build_root, 'qemu_domain_normal_g' + name)
  normal_init_files += [normal_source + '::g' + name]
  normal_init_depends += [cargo_targets['qemu_domain_normal_g' + name]]

  if name == 'vfs'
    trace_source = join_paths(build_root, 'qemu_domain_trace_gvfs')
    trace_init_files += [trace_source + '::gvfs']
    trace_init_depends += [cargo_targets['qemu_domain_trace_gvfs']]
  else
    trace_init_files += [normal_source + '::g' + name]
    trace_init_depends += [cargo_targets['qemu_domain_normal_g' + name]]
  endif

  if name == 'virtio_mmio_block'
    crash_source = join_paths(build_root, 'qemu_domain_crash_gvirtio_mmio_block')
    crash_init_files += [crash_source + '::gvirtio_mmio_block']
    crash_init_depends += [cargo_targets['qemu_domain_crash_gvirtio_mmio_block']]
  else
    crash_init_files += [normal_source + '::g' + name]
    crash_init_depends += [cargo_targets['qemu_domain_normal_g' + name]]
  endif
endforeach

normal_init_args = ['--ensure-bin']
trace_init_args = ['--ensure-bin']
crash_init_args = ['--ensure-bin']
foreach spec : normal_init_files
  normal_init_args += ['--file', spec]
endforeach
foreach spec : trace_init_files
  trace_init_args += ['--file', spec]
endforeach
foreach spec : crash_init_files
  crash_init_args += ['--file', spec]
endforeach
normal_init_args += ['--symlink', 'bin/sh::bash']
trace_init_args += ['--symlink', 'bin/sh::bash']
crash_init_args += ['--symlink', 'bin/sh::bash']

initramfs_specs = [
  {
    'name': 'qemu_initramfs_normal',
    'output': 'qemu_initramfs_normal.cpio.gz',
    'args': normal_init_args,
    'depends': normal_init_depends,
  },
  {
    'name': 'qemu_initramfs_trace',
    'output': 'qemu_initramfs_trace.cpio.gz',
    'args': trace_init_args,
    'depends': trace_init_depends,
  },
  {
    'name': 'qemu_initramfs_crash',
    'output': 'qemu_initramfs_crash.cpio.gz',
    'args': crash_init_args,
    'depends': crash_init_depends,
  },
]
initramfs_targets = {}
foreach spec : initramfs_specs
  initramfs_targets += {
    spec['name']: custom_target(
      spec['name'],
      output: spec['output'],
      command: [
        python,
        package_script,
        'initramfs',
        '--output',
        '@OUTPUT@',
      ] + spec['args'],
      depends: spec['depends'],
      depend_files: files('src/user/bin/bash'),
      build_by_default: false,
    ),
  }
endforeach

# ---------------------------------------------------------------------------
# QEMU FAT disks
# ---------------------------------------------------------------------------

disk_file_specs = [
  join_paths(build_root, 'qemu_guest_init') + '::init',
  bash_source + '::bash',
  join_paths(build_root, 'qemu_guest_fat_identity') + '::fat-identity',
  join_paths(build_root, 'qemu_guest_page_cache') + '::page-cache',
  join_paths(build_root, 'qemu_guest_dvfs') + '::dvfs',
  join_paths(build_root, 'qemu_guest_dlog') + '::dlog',
  join_paths(build_root, 'qemu_guest_dtest') + '::dtest',
  join_paths(build_root, 'qemu_guest_dtask') + '::dtask',
  join_paths(build_root, 'qemu_guest_dnet') + '::dnet',
  join_paths(build_root, 'qemu_capp_hello') + '::hello',
  join_paths(build_root, 'qemu_capp_llama2') + '::llama2',
]
disk_depends = [
  cargo_targets['qemu_guest_rust'],
  cargo_targets['qemu_guest_ftest'],
  capp_targets['qemu_capp_hello'],
  capp_targets['qemu_capp_llama2'],
]
foreach entry : domain_entries
  if entry['group'] != 'disk'
    continue
  endif
  name = entry['name']
  source = join_paths(build_root, 'qemu_domain_normal_g' + name)
  disk_file_specs += [source + '::g' + name]
  disk_file_specs += [source + '::domains/g' + name]
  disk_depends += [cargo_targets['qemu_domain_normal_g' + name]]
endforeach

disk_args = [
  '--size-mb',
  '72',
  '--text',
  'hello.txt::alien isolation block read ok\n',
  '--dir',
  'domains',
]
foreach spec : disk_file_specs
  disk_args += ['--file', spec]
endforeach

fat_specs = [
  {
    'name': 'qemu_disk_base',
    'output': 'qemu_disk_base.img',
    'args': disk_args,
    'depend_files': files('src/user/bin/bash'),
  },
]
if have_models and 2 in qemu_harts
  models_disk_specs = disk_file_specs + [
    stories_model + '::stories260K.bin',
    tokenizer_model + '::tok512.bin',
  ]
  models_disk_args = [
    '--size-mb',
    '72',
    '--text',
    'hello.txt::alien isolation block read ok\n',
    '--dir',
    'domains',
  ]
  foreach spec : models_disk_specs
    models_disk_args += ['--file', spec]
  endforeach
  fat_specs += [{
    'name': 'qemu_disk_models',
    'output': 'qemu_disk_models.img',
    'args': models_disk_args,
    'depend_files': files(
      'src/user/bin/bash',
      'src/user/capps/models/stories260K.bin',
      'src/user/capps/models/tok512.bin',
    ),
  }]
endif

fat_targets = {}
foreach spec : fat_specs
  fat_targets += {
    spec['name']: custom_target(
      spec['name'],
      output: spec['output'],
      command: [
        python,
        package_script,
        'fat',
        '--output',
        '@OUTPUT@',
      ] + spec['args'],
      depends: disk_depends,
      depend_files: spec['depend_files'],
      build_by_default: false,
    ),
  }
endforeach

# ---------------------------------------------------------------------------
# QEMU named image aliases
# ---------------------------------------------------------------------------

foreach hart : qemu_harts
  hart_text = hart.to_string()
  alias_target(
    'qemu-smp-' + hart_text,
    [
      cargo_targets['qemu_kernel_smp_' + hart_text],
      initramfs_targets['qemu_initramfs_normal'],
      fat_targets['qemu_disk_base'],
    ],
  )
endforeach
alias_target(
  'qemu-trace-smp-2',
  [
    cargo_targets['qemu_kernel_smp_2'],
    initramfs_targets['qemu_initramfs_trace'],
    fat_targets['qemu_disk_base'],
  ],
)
alias_target(
  'qemu-crash-smp-2',
  [
    cargo_targets['qemu_kernel_smp_2'],
    initramfs_targets['qemu_initramfs_crash'],
    fat_targets['qemu_disk_base'],
  ],
)
if have_models and 2 in qemu_harts
  alias_target(
    'qemu-models-smp-2',
    [
      cargo_targets['qemu_kernel_smp_2'],
      initramfs_targets['qemu_initramfs_normal'],
      fat_targets['qemu_disk_models'],
    ],
  )
endif

message('resolved @0@ domain manifests and @1@ QEMU hart configurations'.format(
  domain_entries.length(),
  qemu_harts.length(),
))
