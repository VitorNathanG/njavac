public class RepeatedLocalClass {
    public static void main(String[] args) {
        class Local {
        }
        {
            class Local { // error: NJS0001
            }
        }
    }
}
