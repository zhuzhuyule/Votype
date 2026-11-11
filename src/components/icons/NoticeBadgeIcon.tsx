import React from "react";

export const NoticeBadgeIcon: React.FC<{ className?: string }> = ({
  className,
}) => (
  <svg className={className} viewBox="0 0 16 16" aria-hidden="true">
    <circle cx="8" cy="8" r="8" fill="currentColor" />
    <path d="M8 4v4.6" stroke="white" strokeWidth="2" strokeLinecap="round" />
    <path
      d="M8 11.8v.01"
      stroke="white"
      strokeWidth="2.2"
      strokeLinecap="round"
    />
  </svg>
);
