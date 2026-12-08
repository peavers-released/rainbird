import { HStack } from "@astryxdesign/core/HStack";
import { Text } from "@astryxdesign/core/Text";
import { VStack } from "@astryxdesign/core/VStack";
import type { Program } from "../api";
import { dayName } from "../format";
import { span, week, type Day } from "../week";

const DAY_MINUTES = 24 * 60;

/** One day's starts along a 24-hour track: a block per start, the time now as a line. */
function Track({ day, now, isToday }: { day: Day; now: Date; isToday: boolean }) {
  const minute = now.getHours() * 60 + now.getMinutes();
  return (
    <svg className="week-track" viewBox={`0 0 ${DAY_MINUTES} 28`} preserveAspectRatio="none" aria-hidden="true">
      <rect className="week-track-ground" x={0} y={0} width={DAY_MINUTES} height={28} />
      {day.runs.map((r) => (
        <rect
          key={`${r.program}-${r.start}`}
          className="week-run"
          data-past={(isToday && r.at + r.minutes <= minute) || undefined}
          x={r.at}
          y={4}
          width={Math.max(r.minutes, 6)}
          height={20}
        />
      ))}
      {isToday && <rect className="week-now" x={minute} y={0} width={2} height={28} />}
    </svg>
  );
}

/**
 * The next seven days: a row a day, its starts as blocks on a 24-hour track
 * and in words beside it. Days that watering is paused say so.
 */
export function WeekGrid({ programs, pausedDays, compact = false }: { programs: Program[]; pausedDays: number; compact?: boolean }) {
  const now = new Date();
  const days = week(programs, now);
  return (
    <VStack gap={compact ? 2 : 3} className="week">
      {!compact && (
        <HStack gap={4} vAlign="center">
          <Text type="supporting" className="week-day-label week-axis-gap">
            {""}
          </Text>
          <HStack hAlign="between" className="week-hours week-day">
            {["00:00", "06:00", "12:00", "18:00", "24:00"].map((t) => (
              <Text key={t} type="inherit">
                {t}
              </Text>
            ))}
          </HStack>
        </HStack>
      )}
      {days.map((day, i) => {
        const held = i < pausedDays;
        return (
          <HStack key={day.date.toDateString()} gap={4} vAlign="center" wrap={compact ? "nowrap" : "wrap"}>
            <Text type="label" className="week-day-label" color={i === 0 ? "primary" : "secondary"}>
              {dayName(day.date, now)}
            </Text>
            <VStack gap={1} className="week-day">
              <Track day={day} now={now} isToday={i === 0} />
              {!compact && (
                <Text type="supporting" color="secondary" className="mono">
                  {day.runs.length === 0
                    ? "No watering"
                    : day.runs.map((r) => `${span(r)} ${r.name}`).join(" · ")}
                  {held && day.runs.length > 0 ? " · skipped, watering is paused" : ""}
                </Text>
              )}
            </VStack>
          </HStack>
        );
      })}
    </VStack>
  );
}

