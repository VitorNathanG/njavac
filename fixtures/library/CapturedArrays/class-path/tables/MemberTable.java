package tables;

public class MemberTable<T extends MemberTable.Member & Runnable> {
    public static class Member {
        public String name() {
            return "member";
        }
    }

    static class RunningMember extends Member implements Runnable, Comparable<String> {
        public void run() {
            System.out.println("run");
        }

        public int compareTo(String other) {
            return other.length();
        }
    }

    public static class ActionTable<T extends Runnable & Comparable<String>> {
        private final T[] actions;

        ActionTable(T[] actions) {
            this.actions = actions;
        }

        public T[] actions() {
            return actions;
        }
    }

    private final T[] members;

    private MemberTable(T[] members) {
        this.members = members;
    }

    public T[] members() {
        return members;
    }

    public static MemberTable<?> table() {
        return new MemberTable<>(new RunningMember[] {new RunningMember()});
    }

    public static ActionTable<?> actionTable() {
        return new ActionTable<>(new RunningMember[] {new RunningMember()});
    }
}
