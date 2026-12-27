// Лист «О программе и лицензии»: фраза про LGPLv2.1, установленная версия, ссылка на
// исходники из манифеста и тексты лицензий (их отдаёт бэкенд) — то, что требует ffmpeg.org/legal.html.
import { Collapse, UnstyledButton } from "@mantine/core";
import { IconArrowUpRight, IconChevronRight } from "@tabler/icons-react";
import { Fragment, type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import type { BundledLicenses } from "../../scripts/licenses.mjs";
import { api } from "../lib/api";
import type { EngineStatus, LicenseInfo } from "../lib/contract";
import { component, isInstalled, toolLabel } from "../lib/engine";
import {
  type LicenseGroup,
  type LicenseSpan,
  bundledGroups,
  groupLicenses,
  isWebUrl,
  lgplShort,
  licenseLabel,
  licenseSpans,
  otherLibrariesUrl,
  reflowLicense,
  shortUrl,
} from "../lib/licenses";
import { assertNever } from "../lib/exhaustive";
import { useTruncated } from "../lib/truncated";
import { useI18n } from "../i18n";
import classes from "./AboutPage.module.css";

/** Ссылка в браузер: адрес — из манифеста инструментов */
function SourceLink({ url, label }: { url: string; label: string }) {
  return (
    <UnstyledButton className={classes.sourceLink} onClick={() => api().openUrl(url)} title={url}>
      <span className={classes.sourceLabel}>{label}</span>
      <span className={classes.sourceUrl}>{shortUrl(url)}</span>
      <IconArrowUpRight size={13} stroke={1.8} className={classes.sourceIcon} />
    </UnstyledButton>
  );
}

function Span({ span }: { span: LicenseSpan }) {
  switch (span.kind) {
    case "text":
      return <>{span.text}</>;
    case "strong":
      return <strong>{span.text}</strong>;
    case "em":
      return <em>{span.text}</em>;
    case "code":
      return <code>{span.text}</code>;
    default:
      return assertNever(span.kind);
  }
}

/** Текст лицензии: абзацы, пункты списков с отступом по вложенности, заголовки. */
function LicenseText({ text }: { text: string }) {
  return (
    <div className={classes.licenseText} data-selectable>
      {reflowLicense(text).map((block, i) => (
        <div key={i} className={classes.licenseBlock} data-kind={block.kind}>
          {block.lines.map((line, j) => (
            <p key={j} style={line.depth ? { paddingLeft: `${line.depth * 1.25}em` } : undefined}>
              {licenseSpans(line.text).map((span, k) => (
                <Span key={k} span={span} />
              ))}
            </p>
          ))}
        </div>
      ))}
    </div>
  );
}

/** Раскрывающаяся строка. Содержимое закрытой не рисуется: библиотек сотни, у каждой — свой текст. */
function Row({
  name,
  version,
  side,
  open,
  onToggle,
  children,
}: {
  name: string;
  version?: string | null;
  side: string;
  open: boolean;
  onToggle: () => void;
  children: ReactNode;
}) {
  const sideRef = useRef<HTMLSpanElement>(null);
  const cut = useTruncated(sideRef, side);
  return (
    <div className={classes.license}>
      <button type="button" className={classes.licenseHead} aria-expanded={open} onClick={onToggle}>
        <IconChevronRight size={13} stroke={2} className={classes.licenseChevron} data-open={open || undefined} />
        <span className={classes.licenseTitle}>
          <span className={classes.licenseName}>
            {name}
            {version ? <span className={classes.licenseVersion}> {version}</span> : null}
          </span>
        </span>
        <span className={classes.licenseId} ref={sideRef} title={cut ? side : undefined}>
          {side}
        </span>
      </button>
      <Collapse expanded={open} transitionDuration={150} keepMounted={false}>
        <div className={classes.licenseBody}>{children}</div>
      </Collapse>
    </div>
  );
}

/**
 * Строка библиотеки: имя, версия, лицензия. Раскрытая — её документы: у нескольких —
 * с подзаголовками, у одного — просто текст. target — документ, к которому прокрутить при открытии.
 */
function LicenseRow({
  group,
  open,
  target,
  onToggle,
}: {
  group: LicenseGroup;
  open: boolean;
  target?: string | null;
  onToggle: () => void;
}) {
  const { t } = useI18n();
  const targetRef = useRef<HTMLDivElement>(null);
  const many = group.docs.length > 1;
  useEffect(() => {
    if (!open || !target || target === group.docs[0].key) return;
    // После раскрытия (Collapse — 150 мс) — к нужному документу внутри строки
    const id = setTimeout(() => targetRef.current?.scrollIntoView({ block: "start" }), 200);
    return () => clearTimeout(id);
  }, [open, target, group.docs]);
  return (
    <Row name={group.name} version={group.version} side={group.license} open={open} onToggle={onToggle}>
      {isWebUrl(group.source_url) && <SourceLink url={group.source_url} label={t("about.source")} />}
      {group.docs.map((doc) => (
        <div key={doc.key} className={classes.licenseDoc} ref={doc.key === target ? targetRef : undefined}>
          {many && <h4 className={classes.licenseDocTitle}>{t(doc.note ?? "about.note.license")}</h4>}
          <LicenseText text={doc.text} />
        </div>
      ))}
    </Row>
  );
}

/** Библиотеки внутри самого приложения: одна строка, в ней — их список. */
function LibrariesRow({ list, open, onToggle }: { list: LicenseGroup[]; open: boolean; onToggle: () => void }) {
  const { t } = useI18n();
  const [shown, setShown] = useState<LicenseGroup | null>(null);
  return (
    <Row name={t("about.libraries")} side={String(list.length)} open={open} onToggle={onToggle}>
      <div className={classes.licenses}>
        {list.map((g) => (
          <LicenseRow
            key={`${g.name} ${g.version}`}
            group={g}
            open={shown === g}
            onToggle={() => setShown((cur) => (cur === g ? null : g))}
          />
        ))}
      </div>
    </Row>
  );
}

/**
 * Временная строка Windows: библиотеки сборки BtbN без своих текстов в компоненте —
 * ведём на страницу выпуска сборки (otherLibrariesUrl).
 */
function OtherLibrariesRow({ url }: { url: string }) {
  const { t } = useI18n();
  return (
    <div className={classes.license}>
      <UnstyledButton className={classes.licenseHead} onClick={() => api().openUrl(url)} title={url}>
        <IconArrowUpRight size={13} stroke={2} className={classes.licenseChevron} />
        <span className={classes.licenseTitle}>
          <span className={classes.licenseName}>{t("about.otherLibraries")}</span>
          <span className={classes.licenseNote}>{t("about.otherLibraries.note")}</span>
        </span>
      </UnstyledButton>
    </div>
  );
}

/** Ключ строки со списком библиотек: такого имени у компонента не бывает */
const LIBRARIES = "";

export function AboutPage({ engine, initialLicense }: { engine: EngineStatus | null; initialLicense: string | null }) {
  const { t } = useI18n();
  const [licenses, setLicenses] = useState<LicenseInfo[] | null>(null);
  const [bundled, setBundled] = useState<BundledLicenses | null>(null);
  const [failed, setFailed] = useState(false);
  const [version, setVersion] = useState<string | null>(null);
  const [open, setOpen] = useState<string | null>(initialLicense ? licenseLabel(initialLicense).name : null);

  useEffect(() => {
    let alive = true;
    api()
      .licenses()
      .then((list) => alive && setLicenses(list))
      .catch(() => alive && setFailed(true));
    void import("virtual:licenses").then((m) => alive && setBundled(m.default));
    api()
      .appVersion()
      .then((v) => alive && setVersion(v))
      .catch(() => undefined);
    return () => {
      alive = false;
    };
  }, []);

  const ff = component(engine, "ffmpeg");
  const own = isInstalled(ff) ? ff : null;
  const lgpl = lgplShort(own?.license ?? null);
  const inside = useMemo(() => bundled && bundledGroups(bundled, version), [bundled, version]);
  const groups = licenses ? groupLicenses(licenses) : null;
  const others = groups ? otherLibrariesUrl(groups, own) : null;
  const openKey = (key: string | null) => (key ? licenseLabel(key).name : null);
  const [target] = useState<string | null>(initialLicense);
  const row = (name: string) => ({
    open: open === name,
    onToggle: () => setOpen((cur) => (cur === name ? null : name)),
  });

  return (
    <div className={classes.about}>
      {version && <p className={classes.appName}>{t("about.app", { version })}</p>}
      {own && lgpl && (
        <div className={classes.ffmpegNote}>
          <p className={classes.ffmpegSentence}>{t("about.ffmpeg", { license: lgpl })}</p>
          <p className={classes.hint}>
            {toolLabel("ffmpeg")} {own.version} · {own.license}
          </p>
          {isWebUrl(own.source_url) && <SourceLink url={own.source_url} label={t("about.source")} />}
        </div>
      )}
      <section className={classes.section}>
        <h3 className={classes.heading}>{t("about.licenses")}</h3>
        <div className={classes.licenses}>
          {inside && <LicenseRow group={inside.app} {...row(inside.app.name)} />}
          {inside && <LibrariesRow list={inside.libraries} {...row(LIBRARIES)} />}
          {groups?.map((g) => (
            <Fragment key={g.name}>
              <LicenseRow group={g} target={openKey(target) === g.name ? target : null} {...row(g.name)} />
              {g.name === "FFmpeg" && others && <OtherLibrariesRow url={others} />}
            </Fragment>
          ))}
        </div>
        {licenses === null && !failed && <p className={classes.hint}>{t("about.loading")}</p>}
        {failed && (
          <p className={classes.hint} data-warning>
            {t("about.failed")}
          </p>
        )}
      </section>
    </div>
  );
}
