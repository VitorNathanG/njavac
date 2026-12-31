package chains;

public class Middle<A, M extends Owner<A>, S> {
    @SuppressWarnings({"unchecked", "rawtypes"})
    public Last<M, ? super S> last = new Last(new Text());

    @SuppressWarnings({"unchecked", "rawtypes"})
    public static <S> Start<?, S> start() {
        return new Start();
    }

    public static Start<?, Text> texts() {
        return start();
    }

    public static class Start<A, S> {
        public Middle<A, ?, S> middle = new Middle<>();
    }

    public static class Last<M, L extends M> {
        public M value;

        Last(M value) {
            this.value = value;
        }
    }

    public static class Text extends Owner<String> {
    }
}
