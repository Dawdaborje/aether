-- Approval requests of workflow moves, their answers, and standing delegations while away (see
-- docs/architecture/approvals.md). Written only by the kernel.
DEFINE TABLE IF NOT EXISTS approval_requests;
DEFINE FIELD IF NOT EXISTS plugin ON TABLE approval_requests TYPE string;
DEFINE FIELD IF NOT EXISTS model ON TABLE approval_requests TYPE string;
DEFINE FIELD IF NOT EXISTS model_table ON TABLE approval_requests TYPE string;
DEFINE FIELD IF NOT EXISTS record ON TABLE approval_requests TYPE string;
DEFINE FIELD IF NOT EXISTS transition ON TABLE approval_requests TYPE string;
DEFINE FIELD IF NOT EXISTS requester ON TABLE approval_requests TYPE string;
DEFINE FIELD IF NOT EXISTS version ON TABLE approval_requests TYPE string;
DEFINE FIELD IF NOT EXISTS steps ON TABLE approval_requests TYPE array DEFAULT [];
DEFINE FIELD IF NOT EXISTS step ON TABLE approval_requests TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS step_started ON TABLE approval_requests TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS deadline ON TABLE approval_requests TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS reminded ON TABLE approval_requests TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS state ON TABLE approval_requests TYPE string
    ASSERT $value IN ['open', 'stuck', 'approved', 'rejected', 'withdrawn', 'voided', 'failed'];
DEFINE FIELD IF NOT EXISTS reason ON TABLE approval_requests TYPE option<string>;
DEFINE FIELD IF NOT EXISTS scope ON TABLE approval_requests TYPE option<string>;
DEFINE FIELD IF NOT EXISTS barred ON TABLE approval_requests TYPE array<string> DEFAULT [];
DEFINE FIELD IF NOT EXISTS approvers ON TABLE approval_requests TYPE array<string> DEFAULT [];
-- The record's title when the request was opened, for lists.
DEFINE FIELD IF NOT EXISTS title ON TABLE approval_requests TYPE option<string>;
-- Places handed over in this step (`[from, to]`), and whose place each approver has (`[person, origin]`).
DEFINE FIELD IF NOT EXISTS handed ON TABLE approval_requests TYPE array DEFAULT [];
DEFINE FIELD IF NOT EXISTS delegated ON TABLE approval_requests TYPE array DEFAULT [];
-- Whether the step's deadline has added the `escalate` approvers.
DEFINE FIELD IF NOT EXISTS escalated ON TABLE approval_requests TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS created_at ON TABLE approval_requests TYPE datetime DEFAULT time::now();
DEFINE FIELD IF NOT EXISTS closed_at ON TABLE approval_requests TYPE option<datetime>;
-- One open request per record and transition, whoever asks at the same moment; a closed one is out of the way.
DEFINE FIELD IF NOT EXISTS live ON TABLE approval_requests
    VALUE IF state IN ['open', 'stuck'] { string::concat(record, '|', transition) } ELSE { <string> id };
DEFINE INDEX IF NOT EXISTS approval_requests_live ON TABLE approval_requests COLUMNS live UNIQUE;
DEFINE INDEX IF NOT EXISTS approval_requests_of ON TABLE approval_requests COLUMNS record, transition, state;
DEFINE INDEX IF NOT EXISTS approval_requests_due ON TABLE approval_requests COLUMNS state, deadline;
DEFINE INDEX IF NOT EXISTS approval_requests_approvers ON TABLE approval_requests COLUMNS approvers;

DEFINE TABLE IF NOT EXISTS approval_answers;
DEFINE FIELD IF NOT EXISTS request ON TABLE approval_answers TYPE string;
DEFINE FIELD IF NOT EXISTS step ON TABLE approval_answers TYPE int;
DEFINE FIELD IF NOT EXISTS person ON TABLE approval_answers TYPE string;
DEFINE FIELD IF NOT EXISTS decision ON TABLE approval_answers TYPE string ASSERT $value IN ['approve', 'reject'];
DEFINE FIELD IF NOT EXISTS reason ON TABLE approval_answers TYPE option<string>;
DEFINE FIELD IF NOT EXISTS version ON TABLE approval_answers TYPE string;
DEFINE FIELD IF NOT EXISTS delegated_from ON TABLE approval_answers TYPE option<string>;
DEFINE FIELD IF NOT EXISTS self_approved ON TABLE approval_answers TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS void ON TABLE approval_answers TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS at ON TABLE approval_answers TYPE datetime DEFAULT time::now();
DEFINE INDEX IF NOT EXISTS approval_answers_of ON TABLE approval_answers COLUMNS request, person, void;

DEFINE TABLE IF NOT EXISTS approval_away;
DEFINE FIELD IF NOT EXISTS person ON TABLE approval_away TYPE string;
DEFINE FIELD IF NOT EXISTS to ON TABLE approval_away TYPE string;
DEFINE FIELD IF NOT EXISTS until ON TABLE approval_away TYPE datetime;
DEFINE INDEX IF NOT EXISTS approval_away_person ON TABLE approval_away COLUMNS person UNIQUE;
