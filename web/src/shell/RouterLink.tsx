import { forwardRef, type AnchorHTMLAttributes } from "react";
import { Link } from "react-router";

/**
 * Astryx draws every link through this, so links route inside the page. Another site, a section
 * of this page, and anything under /api/ (sign-in and sign-out are server redirects, which a
 * client-side route would swallow) stay real navigations.
 */
export const RouterLink = forwardRef<HTMLAnchorElement, AnchorHTMLAttributes<HTMLAnchorElement>>(function RouterLink({ href, ...rest }, ref) {
  if (!href || /^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith("#") || href.startsWith("//") || href.startsWith("/api/")) {
    return <a ref={ref} href={href} {...rest} rel={rest.rel ?? (rest.target === "_blank" ? "noreferrer" : undefined)} />;
  }
  return <Link ref={ref} to={href} {...rest} />;
});
