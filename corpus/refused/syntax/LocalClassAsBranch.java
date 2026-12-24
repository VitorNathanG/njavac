public class LocalClassAsBranch {
    public static void main(String[] args) {
        if (args.length == 0)
            class Local { // error: NJP0001
            }
    }
}
