import { ArrowDownRight, ArrowUpRight, Minus } from "lucide-react";
import { type ReactNode } from "react";
import { SourceBadges, type Source } from "@/components/source-badge";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { formatDelta, formatExact, formatPercent } from "@/lib/format";
import { cn } from "@/lib/utils";

export function Panel({
  title,
  description,
  action,
  children,
  className,
  bodyClassName,
  source,
}: {
  title: ReactNode;
  description?: ReactNode;
  source?: Source | Source[];
  action?: ReactNode;
  children: ReactNode;
  className?: string;
  bodyClassName?: string;
}) {
  return (
    <section className={cn("flex min-w-0 flex-col overflow-hidden rounded-xl border border-border bg-card", className)}>
      <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2 px-5 pt-4 pb-3">
        <div className="min-w-0">
          <h2 className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[14px] font-medium text-balance text-foreground">
            {title}
            <SourceBadges source={source} />
          </h2>
          {description ? <p className="mt-0.5 text-xs text-pretty text-muted-foreground">{description}</p> : null}
        </div>
        {action}
      </div>
      <div className={cn("flex-1 px-5 pb-5", bodyClassName)}>{children}</div>
    </section>
  );
}

export function Delta({ value, previous, format, goodWhenUp = true }: { value: number | null; previous: number | null; format: "count" | "percent"; goodWhenUp?: boolean }) {
  const delta = formatDelta(value, previous, format);
  if (!delta) return null;
  const good = delta.direction === 0 ? null : (delta.direction > 0) === goodWhenUp;
  const Icon = delta.direction > 0 ? ArrowUpRight : delta.direction < 0 ? ArrowDownRight : Minus;
  return (
    <span
      className={cn(
        "inline-flex shrink-0 items-center gap-0.5 text-[11px] font-medium whitespace-nowrap tnum",
        good === null ? "text-muted-foreground" : good ? "text-[var(--orchid-success)]" : "text-[var(--orchid-danger)]",
      )}
    >
      <Icon className="size-3" aria-hidden />
      {delta.text}
    </span>
  );
}

export function Stat({ label, value, sub, delta, source }: { label: string; value: ReactNode; sub?: ReactNode; delta?: ReactNode; source?: Source | Source[] }) {
  return (
    <div className="grid content-start gap-1">
      <span className="flex flex-wrap items-center gap-1.5">
        <span className="text-xs text-muted-foreground">{label}</span>
        <SourceBadges source={source} />
      </span>
      <span className="text-2xl leading-none font-semibold text-foreground tnum">{value}</span>
      {sub || delta ? (
        <span className="mt-0.5 flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
          {delta}
          {sub}
        </span>
      ) : null}
    </div>
  );
}

const FUNNEL_RAMP = ["var(--chart-1)", "color-mix(in oklab, var(--chart-1) 78%, var(--card))", "color-mix(in oklab, var(--chart-1) 58%, var(--card))", "color-mix(in oklab, var(--chart-1) 42%, var(--card))"];

export type FunnelStep = { key: string; label: string; value: number | null; display?: string; previous?: number | null; source?: Source | Source[] };

export function Funnel({ steps, note }: { steps: FunnelStep[]; note?: ReactNode }) {
  const first = steps[0]?.value ?? 0;
  return (
    <div className="grid gap-3">
      <ol className="grid gap-2.5">
        {steps.map((step, i) => {
          const prev = i > 0 ? steps[i - 1]!.value : null;
          const share = first && step.value !== null ? step.value / first : null;
          const conversion = prev && step.value !== null ? step.value / prev : null;
          const before = i > 0 ? steps[i - 1]!.previous : null;
          const previousConversion = before && step.previous != null ? step.previous / before : null;
          return (
            <li key={step.key} className="grid gap-1">
              <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 text-[13px]">
                <span className="flex min-w-0 items-center gap-1.5">
                  <span className="truncate font-medium text-foreground">{step.label}</span>
                  <SourceBadges source={step.source} />
                </span>
                <span className="ml-auto flex shrink-0 items-center gap-2 tnum sm:gap-3">
                  {i > 0 && previousConversion !== null ? <Delta value={conversion} previous={previousConversion} format="percent" /> : null}
                  {i > 0 ? <span className="text-xs text-muted-foreground">{formatPercent(conversion)}<span className="hidden sm:inline"> of previous</span></span> : null}
                  <span className="font-semibold">{step.display ?? formatExact(step.value)}</span>
                </span>
              </div>
              <Tooltip delayDuration={80}>
                <TooltipTrigger asChild>
                  <div tabIndex={0} className="h-5 w-full overflow-hidden rounded-md bg-surface-subtle outline-none focus-visible:ring-2 focus-visible:ring-ring/50">
                    <div
                      className="h-full rounded-md"
                      style={{ width: `${Math.max(share ?? 0, 0.006) * 100}%`, backgroundColor: FUNNEL_RAMP[Math.min(i, FUNNEL_RAMP.length - 1)] }}
                    />
                  </div>
                </TooltipTrigger>
                <TooltipContent side="top" className="text-xs">
                  <span className="font-semibold tnum">{step.display ?? formatExact(step.value)}</span> {step.label.toLowerCase()} · {formatPercent(share)} of the first step
                </TooltipContent>
              </Tooltip>
            </li>
          );
        })}
      </ol>
      {note ? <p className="text-xs text-muted-foreground">{note}</p> : null}
    </div>
  );
}

export function PageHeader({ title, description, children }: { title: string; description?: ReactNode; children?: ReactNode }) {
  return (
    <div className="flex flex-wrap items-end justify-between gap-4">
      <div>
        <h1 className="text-xl font-semibold text-balance text-foreground">{title}</h1>
        {description ? <p className="mt-1 max-w-2xl text-[13px] text-pretty text-muted-foreground">{description}</p> : null}
      </div>
      {children}
    </div>
  );
}
