import type { ReactNode } from "react";
import { Banner } from "@astryxdesign/core/Banner";
import { Button } from "@astryxdesign/core/Button";
import { Heading } from "@astryxdesign/core/Heading";
import { HStack } from "@astryxdesign/core/HStack";
import { Spinner } from "@astryxdesign/core/Spinner";
import { Text } from "@astryxdesign/core/Text";
import { VStack } from "@astryxdesign/core/VStack";

/**
 * The one head every page opens with: the title, one sentence on what the
 * page is for, the page's own controls, then headline figures on their own line.
 */
export function PageHead({
  title,
  description,
  figures,
  actions,
}: {
  title: string;
  description?: ReactNode;
  figures?: { label: string; value: ReactNode; note?: ReactNode }[];
  actions?: ReactNode;
}) {
  return (
    <VStack as="header" gap={4} paddingBlockEnd={4} className="page-head">
      <HStack gap={4} hAlign="between" vAlign="start" wrap="wrap">
        <VStack gap={2} className="page-head-copy">
          <Heading level={1} type="display-3" textWrap="balance">
            {title}
          </Heading>
          {description && (
            <Text as="p" color="secondary" className="page-description">
              {description}
            </Text>
          )}
        </VStack>
        {actions && (
          <HStack gap={2} vAlign="center" wrap="wrap" className="page-head-actions">
            {actions}
          </HStack>
        )}
      </HStack>
      {!!figures?.length && <Figures items={figures} />}
    </VStack>
  );
}

/**
 * A region of a page: no panel and no fill, only a hairline across the page
 * above it (`.section` in kit/shell.css), so a page reads as one sheet
 * divided into parts rather than a stack of boxes.
 */
export function Section({ children, label }: { children: ReactNode; label?: string }) {
  return (
    <VStack as="section" gap={4} className="section" aria-label={label}>
      {children}
    </VStack>
  );
}

/** The head of a region: a title, a line on what it holds, its controls. */
export function SectionHead({ title, note, children }: { title: string; note?: ReactNode; children?: ReactNode }) {
  return (
    <VStack gap={0.5}>
      <HStack gap={4} hAlign="between" vAlign="center" wrap="wrap">
        <Heading level={2}>{title}</Heading>
        {children && (
          <HStack gap={2} vAlign="center" wrap="wrap">
            {children}
          </HStack>
        )}
      </HStack>
      {note && (
        <Text as="p" color="secondary" className="section-description">
          {note}
        </Text>
      )}
    </VStack>
  );
}

/** Headline figures: a quiet label, the value large, an optional line under it. */
export function Figures({ items }: { items: { label: string; value: ReactNode; note?: ReactNode }[] }) {
  return (
    <HStack gap={8} wrap="wrap" vAlign="start" className="page-figures">
      {items.map((f) => (
        <VStack key={f.label} gap={0.5}>
          <Text type="label" color="secondary">
            {f.label}
          </Text>
          <Text size="xl" weight="semibold" hasTabularNumbers>
            {f.value}
          </Text>
          {f.note && (
            <Text type="supporting" color="secondary">
              {f.note}
            </Text>
          )}
        </VStack>
      ))}
    </HStack>
  );
}

/**
 * One setting: its title and what it does on the left, its control on the
 * right; under them, a note when the environment pins it.
 */
export function SettingRow({
  title,
  description,
  pinnedBy,
  children,
}: {
  title: string;
  description?: ReactNode;
  pinnedBy?: string | null;
  children: ReactNode;
}) {
  return (
    <HStack gap={6} hAlign="between" vAlign="start" wrap="wrap" paddingBlock={4} className="setting-row">
      <VStack gap={1} className="setting-row-copy">
        <Text weight="medium">{title}</Text>
        {description && (
          <Text as="p" type="supporting" color="secondary" className="section-description">
            {description}
          </Text>
        )}
        {pinnedBy && <Pinned by={pinnedBy} />}
      </VStack>
      <HStack gap={2} vAlign="center" className="setting-row-control">
        {children}
      </HStack>
    </HStack>
  );
}

/** Set in the environment, so it cannot change here. */
export function Pinned({ by }: { by: string }) {
  return (
    <Text type="supporting" color="secondary">
      Set by <Text type="code">{by}</Text> in the environment.
    </Text>
  );
}

/** Something still on its way, said in words beside the spinner. */
export function Waiting({ label, note }: { label: string; note?: string }) {
  return (
    <VStack padding={8} gap={3} hAlign="center" role="status" aria-live="polite">
      <Spinner label={label} aria-label={label} />
      {note && (
        <Text type="supporting" color="secondary">
          {note}
        </Text>
      )}
    </VStack>
  );
}

/** A read that failed, with its reason and a way to try again. */
export function Failed({ what, error, retry }: { what: string; error: string; retry: () => void }) {
  return (
    <Banner
      status="error"
      title={`Could not read ${what}`}
      description={error}
      endContent={<Button label="Try again" size="sm" onClick={retry} />}
    />
  );
}

export function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}
