/**
 * Official Votype brand mark (refined purple-indigo glass squircle + circular ring + 3 acoustic bars).
 */
export function VotypeLogo({
  size = 28,
  className = "",
}: {
  size?: number;
  className?: string;
}) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="100 100 824 824"
      fill="none"
      aria-hidden="true"
      className={`shrink-0 ${className}`}
    >
      <defs>
        <linearGradient
          id="votype-official-bg"
          x1="120"
          y1="100"
          x2="904"
          y2="924"
          gradientUnits="userSpaceOnUse"
        >
          <stop offset="0%" stopColor="#4F46E5" />
          <stop offset="52%" stopColor="#6541EA" />
          <stop offset="100%" stopColor="#7C3AED" />
        </linearGradient>
        <radialGradient
          id="votype-official-bloom"
          cx="512"
          cy="205"
          r="510"
          gradientUnits="userSpaceOnUse"
        >
          <stop offset="0%" stopColor="#E3D9FF" stopOpacity="0.24" />
          <stop offset="100%" stopColor="#E3D9FF" stopOpacity="0" />
        </radialGradient>
      </defs>
      <rect x="100" y="100" width="824" height="824" rx="186" fill="url(#votype-official-bg)" />
      <rect x="100" y="100" width="824" height="824" rx="186" fill="url(#votype-official-bloom)" />
      <rect
        x="108"
        y="108"
        width="808"
        height="808"
        rx="178"
        stroke="#FFFFFF"
        strokeOpacity="0.24"
        strokeWidth="14"
      />
      <circle cx="512" cy="512" r="278" stroke="#FFFFFF" strokeWidth="64" />
      <rect x="357" y="408" width="66" height="208" rx="33" fill="#FFFFFF" />
      <rect x="479" y="330" width="66" height="364" rx="33" fill="#FFFFFF" />
      <rect x="601" y="450" width="66" height="124" rx="33" fill="#FFFFFF" />
    </svg>
  );
}
