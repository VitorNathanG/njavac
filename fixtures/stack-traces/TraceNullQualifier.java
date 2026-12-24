public class TraceNullQualifier {
    class Inner {
        Inner(int x) {
        }
    }

    static class Outside extends Inner {
        Outside(TraceNullQualifier outer) {
            outer
                .super(
                    1);
        }
    }

    static TraceNullQualifier none() {
        return null;
    }

    public static void main(String[] args) {
        try {
            new Outside(
                null);
        } catch (NullPointerException e) {
            e.printStackTrace();
        }
        try {
            none()
                .new Inner(
                    3) {
                };
        } catch (NullPointerException e) {
            e.printStackTrace();
        }
        none()
            .new Inner(
                2);
    }
}
