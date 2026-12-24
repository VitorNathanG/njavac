public class VariableOutOfScope {
    public static void main(String[] args) {
        {
            int x = 1;
        }
        System.out.println(x); // error: NJS0001
    }
}
