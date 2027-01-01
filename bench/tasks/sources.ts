import type { Edit } from '../lib/task.ts';

export const commanderFiles = {
  'src/argument.js': 'commander/lib/argument.js',
  'src/command.js': 'commander/lib/command.js',
  'src/error.js': 'commander/lib/error.js',
  'src/help.js': 'commander/lib/help.js',
  'src/option.js': 'commander/lib/option.js',
  'src/suggestSimilar.js': 'commander/lib/suggestSimilar.js',
};

export const cookieFiles = { 'src/index.ts': 'cookie/src/index.ts' };

export const dayjsFiles = {
  'src/constant.js': 'dayjs/src/constant.js',
  'src/index.js': 'dayjs/src/index.js',
  'src/locale/en.js': 'dayjs/src/locale/en.js',
  'src/utils.js': 'dayjs/src/utils.js',
};

export const picomatchFiles = {
  'src/constants.js': 'picomatch/lib/constants.js',
  'src/scan.js': 'picomatch/lib/scan.js',
  'src/utils.js': 'picomatch/lib/utils.js',
};

export const semverFiles = {
  'src/classes/semver.js': 'node-semver/classes/semver.js',
  'src/internal/constants.js': 'node-semver/internal/constants.js',
  'src/internal/debug.js': 'node-semver/internal/debug.js',
  'src/internal/identifiers.js': 'node-semver/internal/identifiers.js',
  'src/internal/parse-options.js': 'node-semver/internal/parse-options.js',
  'src/internal/re.js': 'node-semver/internal/re.js',
};

export const cookieCleanup: Edit[] = [
  {
    file: 'src/index.ts',
    find: String.raw`/[\u0000-\u0020\u007F-\uFFFF",;\\%]/`,
    replace: String.raw`/[^\u0021-\u007E]|[",;\\%]/`,
  },
  { file: 'src/index.ts', find: '  } catch (e) {', replace: '  } catch {' },
];

export const pathCleanup: Edit[] = [
  {
    file: 'src/index.ts',
    find: String.raw`/(?=[{}()\[\]+?!:*\\])/g`,
    replace: String.raw`/(?=[{}()[\]+?!:*\\])/g`,
  },
];
