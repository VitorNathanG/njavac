public class LocalClassOutOfScope {
    public static void main(String[] args) {
        {
            class Local {
            }
        }
        System.out.println(new Local() != null); // error: NJS0001
    }
}
