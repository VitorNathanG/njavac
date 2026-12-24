public class LocalClassBeforeSuper {
    LocalClassBeforeSuper() {
        class Local { // error: NJS1001
        }
        super();
        System.out.println(new Local() != null);
    }

    public static void main(String[] args) {
        new LocalClassBeforeSuper();
    }
}
