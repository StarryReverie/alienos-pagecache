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

k3_harts = [1, 2, 8, 16]
foreach raw : get_option('extra_k3_harts')
  value = raw.to_int()
  if value <= 0
    error('extra_k3_harts entries must be positive')
  endif
  if not (value in k3_harts)
    k3_harts += value
  endif
endforeach
k3_hart_arg = ''
foreach hart : k3_harts
  if k3_hart_arg != ''
    k3_hart_arg += ','
  endif
  k3_hart_arg += hart.to_string()
endforeach
k3_kernel_base = get_option('k3_kernel_base')
k3_nvme_image = get_option('k3_nvme_image')
k3_diag_features = ['k3-diag']
if get_option('k3_pcie_probe')
  k3_diag_features += ['k3-pcie-probe']
endif
if get_option('k3_pcie_init')
  k3_diag_features += ['k3-pcie-init']
endif
k3_diag_features_arg = ''
foreach feature : k3_diag_features
  if k3_diag_features_arg != ''
    k3_diag_features_arg += ','
  endif
  k3_diag_features_arg += feature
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
  '--k3-harts',
  k3_hart_arg,
]
if have_models and 2 in qemu_harts
  manifest_args += ['--have-models']
endif
if k3_nvme_image
  manifest_args += ['--k3-nvme']
endif
configure_file(
  input: files('build-system/manifest.py'),
  output: 'image-manifest.json',
  command: manifest_args,
)

musl_cc = find_program('riscv64-linux-musl-gcc')
cargo_tool = find_program('cargo').full_path()
rustc_tool = find_program('rustc').full_path()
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

qemu_domain_outputs = []
qemu_domain_artifacts = []
qemu_domain_package_args = []
trace_domain_found = false
crash_domain_found = false
foreach entry : domain_entries
  name = entry['name']
  qemu_domain_outputs += ['qemu_domain_normal_g' + name]
  qemu_domain_artifacts += ['g' + name]
  qemu_domain_package_args += ['-p', 'g' + name]
  if name == 'vfs'
    trace_domain_found = true
    cargo_specs += [{
      'name': 'qemu_domain_trace_gvfs',
      'workdir': domains_root,
      'target_dir': join_paths(build_root, 'cargo', 'qemu-domain-trace-' + domain_log.to_lower()),
      'outputs': ['qemu_domain_trace_gvfs'],
      'artifacts': ['gvfs'],
      'cargo_args': domain_cargo_args + [
        '-p',
        'gvfs',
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
        '-p',
        'gvirtio_mmio_block',
        '--features',
        'crash',
      ],
      'env': domain_env,
      'inputs': domain_inputs,
    }]
  endif
endforeach
cargo_specs += [{
  'name': 'qemu_domains_normal',
  'workdir': domains_root,
  'target_dir': join_paths(build_root, 'cargo', 'qemu-domain-normal-' + domain_log.to_lower()),
  'outputs': qemu_domain_outputs,
  'artifacts': qemu_domain_artifacts,
  'cargo_args': domain_cargo_args + qemu_domain_package_args,
  'env': domain_env,
  'inputs': domain_inputs,
}]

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
  'inputs': [user_linker],
}]

cargo_specs += [{
  'name': 'qemu_guest_ftest',
  'workdir': src_root,
  'target_dir': join_paths(build_root, 'cargo', 'qemu-guest-musl'),
  'outputs': ['qemu_guest_fat_identity', 'qemu_guest_page_cache', 'qemu_guest_memory'],
  'artifacts': ['fat-identity', 'page-cache', 'memory'],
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
    '--bin',
    'memory',
  ],
  'env': [
    'RUSTFLAGS=-C link-self-contained=yes -C target-feature=+crt-static -C link-arg='
    + libgcc,
  ],
  'inputs': [musl_cc_path],
}]

# ---------------------------------------------------------------------------
# K3 cargo targets: shell domains, guest binaries, and diagnostic kernels
# ---------------------------------------------------------------------------

k3_domain_env = [
  'PLATFORM=k3',
  'LOG=' + domain_log,
  'CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback',
]
k3_domain_outputs = []
k3_domain_artifacts = []
k3_domain_package_args = []
k3_sd_write_found = false
foreach entry : domain_entries
  name = entry['name']
  if entry['group'] == 'init' or name == 'loopback'
    k3_domain_outputs += ['k3_domain_shell_g' + name]
    k3_domain_artifacts += ['g' + name]
    k3_domain_package_args += ['-p', 'g' + name]
  endif
  if name == 'k3_sd'
    k3_sd_write_found = true
    cargo_specs += [{
      'name': 'k3_domain_shell_write_gk3_sd',
      'workdir': domains_root,
      'target_dir': join_paths(build_root, 'cargo', 'k3-domain-shell-write-' + domain_log.to_lower()),
      'outputs': ['k3_domain_shell_write_gk3_sd'],
      'artifacts': ['gk3_sd'],
      'cargo_args': domain_cargo_args + [
        '-p',
        'gk3_sd',
        '--features',
        'write',
      ],
      'env': k3_domain_env,
      'inputs': domain_inputs,
    }]
  endif
endforeach
cargo_specs += [{
  'name': 'k3_domains_shell',
  'workdir': domains_root,
  'target_dir': join_paths(build_root, 'cargo', 'k3-domain-shell-' + domain_log.to_lower()),
  'outputs': k3_domain_outputs,
  'artifacts': k3_domain_artifacts,
  'cargo_args': domain_cargo_args + k3_domain_package_args,
  'env': k3_domain_env,
  'inputs': domain_inputs,
}]
if not k3_sd_write_found
  error('K3 shell write variant requires the k3_sd domain')
endif

cargo_specs += [{
  'name': 'k3_guest_rust',
  'workdir': src_root,
  'target_dir': join_paths(build_root, 'cargo', 'k3-guest-rust'),
  'outputs': [
    'k3_guest_init',
    'k3_guest_ai',
    'k3_guest_whereami',
    'k3_guest_vstate',
    'k3_guest_vbind',
    'k3_guest_aicore',
    'k3_guest_aipreempt',
    'k3_guest_imecore',
    'k3_guest_imetypes',
    'k3_guest_imepar',
  ],
  'artifacts': [
    'init',
    'ai',
    'whereami',
    'vstate',
    'vbind',
    'aicore',
    'aipreempt',
    'imecore',
    'imetypes',
    'imepar',
  ],
  'cargo_args': [
    'build',
    '--locked',
    '--release',
    '--target',
    'riscv64gc-unknown-none-elf',
    '-p',
    'init',
    '-p',
    'ai',
    '-p',
    'whereami',
    '-p',
    'vstate',
    '-p',
    'vbind',
    '-p',
    'aicore',
    '-p',
    'aipreempt',
    '-p',
    'imecore',
    '-p',
    'imetypes',
    '-p',
    'imepar',
  ],
  'env': ['RUSTFLAGS=-C link-arg=-T' + user_linker],
  'inputs': [user_linker],
}]

foreach hart : k3_harts
  hart_text = hart.to_string()
  diag_output = 'k3_kernel_diag_smp_' + hart_text
  cargo_specs += [{
    'name': diag_output,
    'workdir': src_root,
    'target_dir': join_paths(
      build_root,
      'cargo',
      'k3-kernel-diag-smp-' + hart_text + '-' + k3_kernel_base,
    ),
    'outputs': [diag_output],
    'artifacts': ['kernel'],
    'cargo_args': kernel_cargo_args + ['--features', k3_diag_features_arg],
    'env': [
      'PLATFORM=k3',
      'SMP=' + hart_text,
      'KERNEL_BASE=' + k3_kernel_base,
      'RUSTFLAGS=--cfg getrandom_backend="custom"',
    ],
    'inputs': kernel_inputs,
  }]
endforeach

cargo_targets = {}
foreach spec : cargo_specs
  command = [
    python,
    cargo_script,
    '--workdir',
    spec['workdir'],
    '--target-dir',
    spec['target_dir'],
    '--trace-log',
    cargo_trace,
    '--input-file',
    cargo_tool,
    '--input-file',
    rustc_tool,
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
foreach entry : domain_entries
  name = entry['name']
  cargo_targets += {
    'qemu_domain_normal_g' + name: cargo_targets['qemu_domains_normal'],
  }
  if entry['group'] == 'init' or name == 'loopback'
    cargo_targets += {
      'k3_domain_shell_g' + name: cargo_targets['k3_domains_shell'],
    }
  endif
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
      depend_files: [musl_cc_path],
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
  join_paths(build_root, 'qemu_guest_memory') + '::memory',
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

pressure_disk_args = [
  '--size-mb',
  '160',
  '--text',
  'hello.txt::alien isolation block read ok\n',
  '--dir',
  'domains',
]
foreach spec : disk_file_specs
  pressure_disk_args += ['--file', spec]
endforeach
pattern_script = files('build-system/make_pattern.py')
qemu_large_pattern = custom_target(
  'qemu_large_pattern',
  output: 'qemu_large_pattern.bin',
  command: [
    python,
    pattern_script,
    '--output',
    '@OUTPUT@',
    '--pages',
    '18000',
  ],
  build_by_default: false,
)
pressure_disk_args += [
  '--file',
  join_paths(build_root, 'qemu_large_pattern.bin') + '::memory-beyond-ram-file.bin',
]

fat_specs = [
  {
    'name': 'qemu_disk_base',
    'output': 'qemu_disk_base.img',
    'args': disk_args,
    'depends': [],
    'depend_files': files('src/user/bin/bash'),
  },
  {
    'name': 'qemu_disk_pressure',
    'output': 'qemu_disk_pressure.img',
    'args': pressure_disk_args,
    'depends': [qemu_large_pattern],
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
    'depends': [],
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
      depends: disk_depends + spec['depends'],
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
  alias_target(
    'qemu-trace-smp-' + hart_text,
    [
      cargo_targets['qemu_kernel_smp_' + hart_text],
      initramfs_targets['qemu_initramfs_trace'],
      fat_targets['qemu_disk_base'],
    ],
  )
endforeach
alias_target(
  'qemu-trace-lowmem-smp-2',
  [
    cargo_targets['qemu_kernel_smp_2'],
    initramfs_targets['qemu_initramfs_trace'],
    fat_targets['qemu_disk_base'],
  ],
)
alias_target(
  'qemu-trace-pressure-smp-2',
  [
    cargo_targets['qemu_kernel_smp_2'],
    initramfs_targets['qemu_initramfs_trace'],
    fat_targets['qemu_disk_pressure'],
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

# ---------------------------------------------------------------------------
# K3 initramfs variants, NVMe image, shell kernels, FITs, and aliases
# ---------------------------------------------------------------------------

k3_shell_files = [bash_source + '::bin/bash']
k3_shell_write_files = [bash_source + '::bin/bash']
k3_shell_depends = [cargo_targets['k3_guest_rust']]
k3_shell_write_depends = [cargo_targets['k3_guest_rust']]
foreach entry : domain_entries
  name = entry['name']
  if entry['group'] == 'init'
    normal_source = join_paths(build_root, 'k3_domain_shell_g' + name)
    k3_shell_files += [normal_source + '::g' + name]
    k3_shell_depends += [cargo_targets['k3_domain_shell_g' + name]]
    if name == 'k3_sd'
      write_source = join_paths(build_root, 'k3_domain_shell_write_gk3_sd')
      k3_shell_write_files += [write_source + '::gk3_sd']
      k3_shell_write_depends += [cargo_targets['k3_domain_shell_write_gk3_sd']]
    else
      k3_shell_write_files += [normal_source + '::g' + name]
      k3_shell_write_depends += [cargo_targets['k3_domain_shell_g' + name]]
    endif
  elif name == 'loopback'
    normal_source = join_paths(build_root, 'k3_domain_shell_gloopback')
    k3_shell_files += [normal_source + '::gloopback']
    k3_shell_depends += [cargo_targets['k3_domain_shell_gloopback']]
    k3_shell_write_files += [normal_source + '::gloopback']
    k3_shell_write_depends += [cargo_targets['k3_domain_shell_gloopback']]
  endif
endforeach
k3_guest_names = [
  'init',
  'ai',
  'whereami',
  'vstate',
  'vbind',
  'aicore',
  'aipreempt',
  'imecore',
  'imetypes',
  'imepar',
]
foreach name : k3_guest_names
  source = join_paths(build_root, 'k3_guest_' + name)
  k3_shell_files += [source + '::tests/' + name]
  k3_shell_write_files += [source + '::tests/' + name]
endforeach

k3_shell_args = ['--ensure-bin']
foreach spec : k3_shell_files
  k3_shell_args += ['--file', spec]
endforeach
k3_shell_write_args = ['--ensure-bin']
foreach spec : k3_shell_write_files
  k3_shell_write_args += ['--file', spec]
endforeach
k3_shell_args += ['--symlink', 'bin/sh::bash']
k3_shell_write_args += ['--symlink', 'bin/sh::bash']

k3_initramfs_specs = [
  {
    'name': 'k3_initramfs_diag',
    'output': 'k3_initramfs_diag.cpio.gz',
    'args': ['--text', 'tests/init::K3 diagnostic initramfs'],
    'depends': [],
    'depend_files': [],
  },
  {
    'name': 'k3_initramfs_shell',
    'output': 'k3_initramfs_shell.cpio.gz',
    'args': k3_shell_args,
    'depends': k3_shell_depends,
    'depend_files': files('src/user/bin/bash'),
  },
  {
    'name': 'k3_initramfs_shell_write',
    'output': 'k3_initramfs_shell_write.cpio.gz',
    'args': k3_shell_write_args,
    'depends': k3_shell_write_depends,
    'depend_files': files('src/user/bin/bash'),
  },
]
k3_initramfs_targets = {}
foreach spec : k3_initramfs_specs
  k3_initramfs_targets += {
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
      depend_files: spec['depend_files'],
      build_by_default: false,
    ),
  }
endforeach

if k3_nvme_image
  k3_nvme_target = custom_target(
    'k3_nvme_image',
    output: 'k3_nvme.img',
    command: [
      python,
      package_script,
      'fat',
      '--output',
      '@OUTPUT@',
      '--size-mb',
      '72',
      '--text',
      'HELLO.TXT::alien k3 nvme mount ok\n',
    ],
    build_by_default: false,
  )
endif

k3_shell_kernel_specs = []
foreach hart : k3_harts
  hart_text = hart.to_string()
  normal_output = 'k3_kernel_shell_smp_' + hart_text
  normal_archive = join_paths(build_root, 'k3_initramfs_shell.cpio.gz')
  k3_shell_kernel_specs += [{
    'name': normal_output,
    'target_dir': join_paths(
      build_root,
      'cargo',
      'k3-kernel-shell-smp-' + hart_text + '-' + k3_kernel_base + '-normal',
    ),
    'outputs': [normal_output],
    'artifacts': ['kernel'],
    'cargo_args': kernel_cargo_args + ['--features', 'k3-initrd'],
    'env': [
      'PLATFORM=k3',
      'SMP=' + hart_text,
      'KERNEL_BASE=' + k3_kernel_base,
      'K3_INITRD_PATH=' + normal_archive,
      'RUSTFLAGS=--cfg getrandom_backend="custom"',
    ],
    'inputs': kernel_inputs + [normal_archive],
    'depends': [k3_initramfs_targets['k3_initramfs_shell']],
  }]
  write_output = 'k3_kernel_shell_write_smp_' + hart_text
  write_archive = join_paths(build_root, 'k3_initramfs_shell_write.cpio.gz')
  k3_shell_kernel_specs += [{
    'name': write_output,
    'target_dir': join_paths(
      build_root,
      'cargo',
      'k3-kernel-shell-write-smp-' + hart_text + '-' + k3_kernel_base + '-write',
    ),
    'outputs': [write_output],
    'artifacts': ['kernel'],
    'cargo_args': kernel_cargo_args + ['--features', 'k3-initrd'],
    'env': [
      'PLATFORM=k3',
      'SMP=' + hart_text,
      'KERNEL_BASE=' + k3_kernel_base,
      'K3_INITRD_PATH=' + write_archive,
      'RUSTFLAGS=--cfg getrandom_backend="custom"',
    ],
    'inputs': kernel_inputs + [write_archive],
    'depends': [k3_initramfs_targets['k3_initramfs_shell_write']],
  }]
endforeach

foreach spec : k3_shell_kernel_specs
  command = [
    python,
    cargo_script,
    '--workdir',
    src_root,
    '--target-dir',
    spec['target_dir'],
    '--trace-log',
    cargo_trace,
    '--input-file',
    cargo_tool,
    '--input-file',
    rustc_tool,
    '--export',
    'kernel=' + join_paths(build_root, spec['outputs'][0]),
  ]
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
      depends: spec['depends'],
      build_always_stale: true,
      build_by_default: false,
    ),
  }
endforeach

k3_fit_specs = []
foreach hart : k3_harts
  hart_text = hart.to_string()
  k3_fit_specs += [
    {
      'name': 'k3_fit_diag_smp_' + hart_text,
      'output': 'k3_fit_diag_smp_' + hart_text + '.itb',
      'kernel': 'k3_kernel_diag_smp_' + hart_text,
      'mode': 'diag',
    },
    {
      'name': 'k3_fit_shell_smp_' + hart_text,
      'output': 'k3_fit_shell_smp_' + hart_text + '.itb',
      'kernel': 'k3_kernel_shell_smp_' + hart_text,
      'mode': 'shell',
    },
    {
      'name': 'k3_fit_shell_write_smp_' + hart_text,
      'output': 'k3_fit_shell_write_smp_' + hart_text + '.itb',
      'kernel': 'k3_kernel_shell_write_smp_' + hart_text,
      'mode': 'shell',
    },
  ]
endforeach
k3_fit_targets = {}
foreach spec : k3_fit_specs
  k3_fit_targets += {
    spec['name']: custom_target(
      spec['name'],
      output: spec['output'],
      command: [
        python,
        package_script,
        'fit',
        '--kernel',
        join_paths(build_root, spec['kernel']),
        '--output',
        '@OUTPUT@',
        '--base',
        k3_kernel_base,
        '--mode',
        spec['mode'],
      ],
      depends: [cargo_targets[spec['kernel']]],
      build_by_default: false,
    ),
  }
endforeach

foreach hart : k3_harts
  hart_text = hart.to_string()
  alias_target(
    'k3-diag-smp-' + hart_text,
    [
      k3_fit_targets['k3_fit_diag_smp_' + hart_text],
      k3_initramfs_targets['k3_initramfs_diag'],
    ],
  )
  alias_target(
    'k3-shell-smp-' + hart_text,
    [k3_fit_targets['k3_fit_shell_smp_' + hart_text]],
  )
  alias_target(
    'k3-shell-write-smp-' + hart_text,
    [k3_fit_targets['k3_fit_shell_write_smp_' + hart_text]],
  )
  if k3_nvme_image
    alias_target(
      'k3-shell-nvme-smp-' + hart_text,
      [k3_fit_targets['k3_fit_shell_smp_' + hart_text], k3_nvme_target],
    )
  endif
endforeach

message('resolved @0@ domain manifests, @1@ QEMU harts, and @2@ K3 harts'.format(
  domain_entries.length(),
  qemu_harts.length(),
  k3_harts.length(),
))
