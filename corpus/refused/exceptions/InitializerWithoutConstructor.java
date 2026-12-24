public class InitializerWithoutConstructor {
    {
        if (true) {
            throw new Exception(); // error: NJS0001
        }
    }
}
