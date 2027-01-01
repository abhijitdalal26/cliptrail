import { addDays, startOfDay, startOfWeek } from "date-fns";

export const HEATMAP_WEEKS = 16;

export function weekStart(language: string): 0 | 1 | 2 | 3 | 4 | 5 | 6 {
  try {
    const locale = new Intl.Locale(language) as Intl.Locale & {
      getWeekInfo?: () => { firstDay: number }; weekInfo?: { firstDay: number };
    };
    const first = (locale.getWeekInfo?.() ?? locale.weekInfo)?.firstDay ?? 7;
    return (first % 7) as 0 | 1 | 2 | 3 | 4 | 5 | 6;
  } catch { return 0; }
}
export function heatmapStart(now = Date.now()): Date {
  return addDays(startOfWeek(startOfDay(now), {weekStartsOn:weekStart(navigator.language)}), -7 * (HEATMAP_WEEKS - 1));
}
