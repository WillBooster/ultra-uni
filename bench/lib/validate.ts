import { tasks } from '../tasks/index.ts';
import { checkWorkspace } from './check.ts';
import { baselineName, type Condition, runTool } from './condition.ts';
import { createWorkspace } from './workspace.ts';

/**
 * Confirms for each condition that a check fails where a session starts and passes on the reference solution,
 * and that the check of a lint repair fails when any one defect is left.
 */
export function validateTasks(root: string, conditions: Condition[]): boolean {
  let valid = true;
  const expect = (holds: boolean, problem: string) => {
    if (holds) return;
    valid = false;
    console.log(`  FAIL: ${problem}`);
  };
  for (const task of tasks) {
    for (const condition of conditions) {
      const start = createWorkspace(root, task, condition);
      const solved = createWorkspace(root, task, condition, task.solution);
      const [found, left] = [countFindings(condition, start), countFindings(condition, solved)];
      console.log(`${task.id} [${condition.name}] lint findings: ${found} at the start, ${left} when solved`);
      expect(!checkWorkspace(root, task, start).passed, 'the check passes on the starting state');
      const { passed, message } = checkWorkspace(root, task, solved);
      expect(passed, `the check fails on the reference solution\n${message}`);
      if (task.category !== 'lint-repair' || condition.name !== baselineName) continue;
      for (const edit of task.solution) {
        const partial = createWorkspace(
          root,
          task,
          condition,
          task.solution.filter((other) => other !== edit)
        );
        expect(!checkWorkspace(root, task, partial).passed, `the check misses a defect in ${edit.file}: ${edit.find}`);
      }
    }
  }
  return valid;
}

function countFindings(condition: Condition, directory: string): number {
  const { output } = runTool(condition.lint, directory);
  return output.split('\n').filter((line) => /^\S+:\d+:\d+/u.test(line)).length;
}
