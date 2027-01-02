import { IconDeviceDesktop as Monitor, IconSun as Sun, IconMoon as Moon, IconAlertTriangle as TriangleAlert } from "@tabler/icons-react";
import type { ReactNode } from "react";
import type { useSettingsForm } from "../lib/useSettingsForm";
import { cx } from "../lib/cx";
import { setThemePref } from "../lib/theme";
import type { Settings, ThemePref } from "../lib/types";
import { Segmented } from "./ui";

export function ThemePicker({s, save}: {s: Settings; save: ReturnType<typeof useSettingsForm>["save"]}) {
  return <Segmented<ThemePref>
    value={s.theme}
    onChange={(t) => {
      setThemePref(t, false);
      void save({ theme: t }, "theme");
    }}
    options={[
      { value: "system", label: "System", icon: Monitor },
      { value: "light", label: "Light", icon: Sun },
      { value: "dark", label: "Dark", icon: Moon },
    ]}
  />;
}

export function Row({
  title,
  desc,
  error,
  warning,
  children,
}: {
  title: string;
  desc?: ReactNode;
  error?: string | null;
  warning?: boolean;
  children: ReactNode;
}) {
  return (
    <div className="px-4 py-3.5">
      <div className="flex items-center gap-6">
        <div className="min-w-0 flex-1">
          <div className="text-[13px] font-medium text-fg">{title}</div>
          {desc && <div className="mt-0.5 text-[12px] leading-[1.45] text-fg-3">{desc}</div>}
        </div>
        <div className="shrink-0">{children}</div>
      </div>
      {error && <div className={cx("anim-fade mt-2 text-[12px] font-medium text-danger", warning && "flex items-center gap-1.5")}>
        {warning && <TriangleAlert size={12.5} className="shrink-0" />}{error}</div>}
    </div>
  );
}
