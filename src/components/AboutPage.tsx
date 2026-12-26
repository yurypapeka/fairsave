// Лист «О программе и лицензии»: фраза про LGPLv2.1, установленная версия, ссылка на
// исходники из манифеста и тексты лицензий (их отдаёт бэкенд) — то, что требует ffmpeg.org/legal.html.
import { Collapse, UnstyledButton } from "@mantine/core";
import { IconArrowUpRight, IconChevronRight } from "@tabler/icons-react";
import { Fragment, useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import type { EngineStatus, LicenseInfo } from "../lib/contract";
import { component, isInstalled, toolLabel } from "../lib/engine";
import {
  type LicenseGroup,
  type LicenseSpan,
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
  target: string | null;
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
    <div className={classes.license}>
      <button type="button" className={classes.licenseHead} aria-expanded={open} onClick={onToggle}>
        <IconChevronRight size={13} stroke={2} className={classes.licenseChevron} data-open={open || undefined} />
        <span className={classes.licenseTitle}>
          <span className={classes.licenseName}>
            {group.name}
            {group.version ? <span className={classes.licenseVersion}> {group.version}</span> : null}
          </span>
        </span>
        <span className={classes.licenseId}>{group.license}</span>
      </button>
      <Collapse expanded={open} transitionDuration={150}>
        <div className={classes.licenseBody}>
          {group.docs.map((doc) => (
            <div key={doc.key} className={classes.licenseDoc} ref={doc.key === target ? targetRef : undefined}>
              {many && <h4 className={classes.licenseDocTitle}>{t(doc.note ?? "about.note.license")}</h4>}
              <LicenseText text={doc.text} />
            </div>
          ))}
          {isWebUrl(group.source_url) && <SourceLink url={group.source_url} label={t("about.source")} />}
        </div>
      </Collapse>
    </div>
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

export function AboutPage({ engine, initialLicense }: { engine: EngineStatus | null; initialLicense: string | null }) {
  const { t } = useI18n();
  const [licenses, setLicenses] = useState<LicenseInfo[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [version, setVersion] = useState<string | null>(null);
  const [open, setOpen] = useState<string | null>(initialLicense ? licenseLabel(initialLicense).name : null);

  useEffect(() => {
    let alive = true;
    api()
      .licenses()
      .then((list) => alive && setLicenses(list))
      .catch(() => alive && setFailed(true));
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
  const groups = licenses ? groupLicenses(licenses) : null;
  const others = groups ? otherLibrariesUrl(groups, own) : null;
  const openKey = (key: string | null) => (key ? licenseLabel(key).name : null);
  const [target] = useState<string | null>(initialLicense);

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
        {licenses === null && !failed && <p className={classes.hint}>{t("about.loading")}</p>}
        {failed && (
          <p className={classes.hint} data-warning>
            {t("about.failed")}
          </p>
        )}
        {groups && (
          <div className={classes.licenses}>
            {groups.map((g) => (
              <Fragment key={g.name}>
                <LicenseRow
                  group={g}
                  open={open === g.name}
                  target={openKey(target) === g.name ? target : null}
                  onToggle={() => setOpen((cur) => (cur === g.name ? null : g.name))}
                />
                {g.name === "FFmpeg" && others && <OtherLibrariesRow url={others} />}
              </Fragment>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
