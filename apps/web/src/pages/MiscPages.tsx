import { Link } from "../navigation";
import { IconArrowLeft, IconCompass } from "@vangogh/ui/icons";
import { ActivityList } from "../components/ActivityList";
import { PageHeader } from "../components/AppLayout";

export const ActivityPage = () => (
  <div className="page">
    <PageHeader title="Activity" subtitle="AI runs and comments across every project." />
    <ActivityList />
  </div>
);

/** Q-04 859:155: a 32 px compass in the accent, what happened, and the way home, in the 512 px column. */
export const NotFoundPage = () => (
  <div className="page page--center">
    <div className="first-run not-found">
      <IconCompass className="not-found__icon" aria-hidden="true" />
      <div className="first-run__text">
        <h1 className="first-run__title">Page not found</h1>
        <p>The link may be out of date, or the file may be in Trash.</p>
      </div>
      <Link to="/" className="bui-btn" data-variant="primary" data-size="md">
        <IconArrowLeft aria-hidden="true" />
        Back to Home
      </Link>
    </div>
  </div>
);
