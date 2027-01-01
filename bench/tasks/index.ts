import type { Task } from '../lib/task.ts';
import { editTasks } from './edit.ts';
import { featureTasks } from './feature.ts';
import { repairTasks } from './repair.ts';

export const tasks: Task[] = [...featureTasks, ...repairTasks, ...editTasks];
