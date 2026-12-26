// Значок ссылки в поле: по наведению — с каких сайтов можно скачать.
import { Tooltip } from "@mantine/core";
import { useI18n } from "../i18n";
import classes from "./SitesTip.module.css";

/** Каждый проверен скачиванием без входа (26.12.2026). Vimeo и Reddit без входа не отдают ничего. */
const SITES = [
  ["YouTube", "TikTok", "Instagram"],
  ["Facebook", "X", "Twitch"],
  ["SoundCloud", "Bandcamp", "Mixcloud"],
  ["Dailymotion", "Bilibili", "Rumble"],
  ["VK", "Rutube", "OK.ru"],
  ["Telegram", "Bluesky", "Pinterest"],
  ["Google Drive", "Dropbox", "Internet Archive"],
].flat();

interface SitesTipProps {
  disabled: boolean;
  /** Щелчок по значку — щелчок по полю */
  onPress: () => void;
}

export function SitesTip({ disabled, onPress }: SitesTipProps) {
  const { t } = useI18n();
  const more = t("url.moreSites");
  return (
    <Tooltip
      label={
        <span className={classes.sites}>
          {SITES.map((site) => (
            <span key={site}>{site}</span>
          ))}
          <span className={classes.more}>{more}</span>
        </span>
      }
      disabled={disabled}
      openDelay={120}
      position="bottom-start"
      // Секция стоит внутри рамки поля: ровно под полем и в 6 px от него, как заметка о буфере обмена
      offset={{ mainAxis: 7, crossAxis: -1 }}
      maw="none"
    >
      <span
        className={classes.icon}
        role="img"
        aria-label={`${SITES.join(", ")} ${more}`}
        onMouseDown={(e) => {
          e.preventDefault();
          onPress();
        }}
      >
        <LinkIcon />
      </span>
    </Tooltip>
  );
}

/** Два звена цепи, как у значка ссылки в macOS; сетка 24×24 — та же, что у значков Tabler. */
function LinkIcon() {
  return (
    <svg
      width={16}
      height={16}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={2.1}
      strokeLinecap="round"
      aria-hidden
      focusable="false"
    >
      <path d="M6.11 11.34 4.43 13.01A4.64 4.64 0 0 0 10.99 19.57L13.99 16.57A4.64 4.64 0 0 0 12.3 8.93" />
      <path d="M17.89 12.66 19.57 10.99A4.64 4.64 0 0 0 13.01 4.43L10.01 7.43A4.64 4.64 0 0 0 11.7 15.07" />
    </svg>
  );
}
